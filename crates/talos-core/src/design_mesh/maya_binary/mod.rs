mod iff;
mod mesh;
mod nodes;

#[cfg(test)]
mod tests;

use super::geom::{
    apply, box_mesh, cone_mesh, cross3, cylinder_mesh, det3, dot3, from_trs, linear_to_srgb, mul,
    normalize3, plane_mesh, sphere_mesh, torus_mesh, triangulate_ring, Mat4, IDENTITY,
};
use super::{Result, Scene, MAX_INPUT, MAX_TRIANGLES, MAX_VERTICES};
use iff::cm_in_unit;
use mesh::{decode_mesh, MeshData};
use nodes::{Document, Node, NodeKind, NEUTRAL_COLOR};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

const PROVENANCE: &str = "Maya Binary IFF: static meshes, transforms and shader properties";
const INERT_WARNING: &str =
    "Maya scripts and external references are inert and were not evaluated.";
const MAX_SUBDIV: usize = 512;

/// Extract a bounded static engineering scene from a Maya binary scene file.
pub fn scene(bytes: &[u8]) -> Result<Value> {
    let (root_body, wide) = iff::parse_root(bytes)?;
    let mut doc = nodes::parse_document(root_body, wide)?;
    resolve_parents(&mut doc.nodes)?;
    nodes::resolve_connections(&mut doc);
    if !doc.has_header {
        return Err("the Maya binary header group is missing".into());
    }
    let worlds = compute_worlds(&doc)?;
    let mut scene = Scene::new(PROVENANCE, Some(doc.header.units)).with_up_axis("y");
    if doc.header.script_count > 0 {
        scene.warn(INERT_WARNING);
    }
    let (mut used_ids, mut omitted) = (HashSet::new(), false);
    for idx in 0..doc.nodes.len() {
        let node = &doc.nodes[idx];
        if node.kind != NodeKind::Mesh || node.intermediate || !is_visible(&doc, idx) {
            continue;
        }
        let id = unique_id(&node.dag_path, &mut used_ids);
        if !emit_mesh(&doc, idx, worlds[idx], id, &mut scene)? {
            omitted = true;
        }
    }
    if !scene.has_geometry() {
        return Err(if omitted {
            "Maya shapes without stored or supported static topology were omitted".into()
        } else {
            "no supported visible Maya mesh was found".into()
        });
    }
    scene.finish()
}

fn emit_mesh(
    doc: &Document<'_>,
    node_idx: usize,
    world: Mat4,
    unique_id: String,
    scene: &mut Scene,
) -> Result<bool> {
    let Some(data) = decode_mesh(doc, node_idx)? else {
        return Ok(false);
    };
    let node = &doc.nodes[node_idx];
    let (color, material, shader_name, group_name) = resolve_shading(doc, node_idx);
    let (src_v, src_f) = (data.positions.len(), data.faces.len());
    let world_pts: Vec<[f64; 3]> = data.positions.iter().map(|&p| apply(world, p)).collect();
    if world_pts.iter().flatten().any(|&v| !(v as f32).is_finite()) {
        return Err("non-finite Maya world vertex coordinate".into());
    }
    let flip = det3(&world) < 0.0;
    let first_tri = scene.triangle_count();
    let mut mapped: HashMap<usize, u32> = HashMap::new();
    for face in &data.faces {
        let ring: Vec<[f64; 3]> = face.iter().map(|&i| world_pts[i]).collect();
        for [a, b, c] in triangulate_ring(&ring)? {
            let tri = if flip {
                [face[a], face[c], face[b]]
            } else {
                [face[a], face[b], face[c]]
            };
            let mut out = [0u32; 3];
            for k in 0..3 {
                out[k] = match mapped.get(&tri[k]) {
                    Some(&id) => id,
                    None => {
                        let id = scene.vertex(world_pts[tri[k]], Some(color))?;
                        mapped.insert(tri[k], id);
                        id
                    }
                };
            }
            scene.triangle(out)?;
        }
    }
    if scene.triangle_count() == first_tri {
        return Ok(false);
    }
    let mut props = Map::new();
    if let Some(version) = doc.header.version.as_deref() {
        props.insert("maya_version".into(), json!(version));
    }
    props.insert("dag_path".into(), json!(node.dag_path));
    props.insert("node_type".into(), json!("mesh"));
    props.insert("source_vertices".into(), json!(src_v));
    props.insert("source_faces".into(), json!(src_f));
    if let Some(n) = shader_name {
        props.insert("shader".into(), json!(n));
    }
    if let Some(n) = group_name {
        props.insert("shading_group".into(), json!(n));
    }
    if let Some(n) = data.generator {
        props.insert("generator".into(), json!(n));
    }
    let name = non_empty(&node.name).unwrap_or_else(|| "mesh".into());
    scene.object(unique_id, name, first_tri, material, props)?;
    Ok(true)
}

fn non_empty(raw: &str) -> Option<String> {
    let trimmed: String = raw.trim().chars().take(512).collect();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn resolve_shading(
    doc: &Document<'_>,
    node_idx: usize,
) -> ([f32; 3], Option<String>, Option<String>, Option<String>) {
    let Some(&eng) = doc.engine_of_mesh.get(&node_idx) else {
        return (NEUTRAL_COLOR, None, None, None);
    };
    let group_name = non_empty(&doc.nodes[eng].name);
    let Some(&sh) = doc.shader_of_engine.get(&eng) else {
        return (NEUTRAL_COLOR, group_name.clone(), None, group_name);
    };
    let shader = &doc.nodes[sh];
    let shader_name = non_empty(&shader.name);
    let color = shader
        .color
        .filter(|rgb| rgb.iter().all(|v| v.is_finite()))
        .map(|rgb| rgb.map(|v| linear_to_srgb((v as f32).clamp(0.0, 1.0))))
        .unwrap_or(NEUTRAL_COLOR);
    let material = shader_name.clone().or_else(|| group_name.clone());
    (color, material, shader_name, group_name)
}

fn resolve_parents(nodes: &mut [Node<'_>]) -> Result<()> {
    let (mut by_name, mut by_suffix) = (HashMap::new(), HashMap::new());
    for (idx, n) in nodes.iter().enumerate() {
        by_name.entry(n.name.clone()).or_insert(idx);
        let p = n.parent_raw.as_deref().map_or("", |s| s.trim_matches('|'));
        let key = if p.is_empty() {
            format!("|{}", n.name)
        } else {
            format!("|{p}|{}", n.name)
        };
        by_suffix.entry(key).or_insert(idx);
    }
    for node in nodes.iter_mut() {
        let Some(raw) = node.parent_raw.clone() else {
            continue;
        };
        let norm = raw.trim_matches('|');
        let leaf = norm.rsplit('|').next().unwrap_or(norm);
        node.parent_idx = by_suffix
            .get(&format!("|{norm}"))
            .or_else(|| by_name.get(norm))
            .or_else(|| by_name.get(leaf))
            .copied();
    }
    for i in 0..nodes.len() {
        let (mut parts, mut cur) = (vec![nodes[i].name.clone()], nodes[i].parent_idx);
        while let Some(p) = cur {
            if parts.len() > nodes.len() {
                return Err("Maya DAG contains a cyclic parent hierarchy".into());
            }
            parts.push(nodes[p].name.clone());
            cur = nodes[p].parent_idx;
        }
        parts.reverse();
        nodes[i].dag_path = format!("|{}", parts.join("|"));
    }
    Ok(())
}

fn unique_id(dag_path: &str, used: &mut HashSet<String>) -> String {
    let base: String = if dag_path.is_empty() {
        "|mesh".into()
    } else {
        dag_path.chars().take(500).collect()
    };
    if used.insert(base.clone()) {
        return base;
    }
    (1usize..)
        .map(|n| format!("{base}#{n}"))
        .find(|c| used.insert(c.clone()))
        .unwrap_or(base)
}

fn compute_worlds(doc: &Document<'_>) -> Result<Vec<Mat4>> {
    let mut worlds = Vec::with_capacity(doc.nodes.len());
    for idx in 0..doc.nodes.len() {
        let (mut mat, mut cur, mut steps) = (IDENTITY, Some(idx), 0usize);
        while let Some(id) = cur {
            if steps > doc.nodes.len() {
                return Err("Maya DAG contains a cyclic parent hierarchy".into());
            }
            steps += 1;
            let node = &doc.nodes[id];
            if node.kind == NodeKind::Transform {
                mat = mul(local_matrix(node, doc.header.radians), mat);
            }
            cur = node.parent_idx;
        }
        if mat.iter().flatten().any(|v| !v.is_finite()) {
            return Err("non-finite Maya world transform".into());
        }
        worlds.push(mat);
    }
    Ok(worlds)
}

fn local_matrix(node: &Node<'_>, radians: bool) -> Mat4 {
    let [t, r, s, rp, sp] = node.vecs;
    let rot = if radians { r } else { r.map(f64::to_radians) };
    let tr = |v| from_trs(v, [0.0; 3], 0, [1.0; 3]);
    let neg = |v: [f64; 3]| [-v[0], -v[1], -v[2]];
    let m_r = from_trs([0.0; 3], rot, node.ro, [1.0; 3]);
    let m_s = from_trs([0.0; 3], [0.0; 3], 0, s);
    let sp_m = mul(tr(sp), mul(m_s, tr(neg(sp))));
    mul(tr(t), mul(tr(rp), mul(m_r, mul(tr(neg(rp)), sp_m))))
}

fn is_visible(doc: &Document<'_>, idx: usize) -> bool {
    let (mut cur, mut steps) = (Some(idx), 0usize);
    while let Some(id) = cur {
        if steps > doc.nodes.len() {
            return false;
        }
        steps += 1;
        let node = &doc.nodes[id];
        if !node.visibility || doc.layer_hidden.get(&id).copied().unwrap_or(false) {
            return false;
        }
        cur = node.parent_idx;
    }
    true
}

fn primitive_mesh(prim: &Node<'_>, units: &str) -> Result<MeshData> {
    let u = cm_in_unit(units);
    let [w, h, d, r, sr] = prim.dims;
    let [sw, sh, _, sa] = prim.subs;
    let pos = |v: Option<f64>, def: f64| -> Result<f64> {
        let val = v.unwrap_or(def);
        (val.is_finite() && val > 0.0)
            .then_some(val)
            .ok_or_else(|| "invalid Maya primitive dimension".into())
    };
    let sub = |v: Option<i64>, def: usize| -> Result<usize> {
        let val = v.unwrap_or(def as i64);
        (val >= 1 && val as usize <= MAX_SUBDIV)
            .then_some(val as usize)
            .ok_or_else(|| "invalid Maya primitive subdivision".into())
    };
    let (mut positions, tris, src_axis) = match prim.kind {
        NodeKind::PolyCube => {
            let (v, t) = box_mesh(pos(w, u)?, pos(h, u)?, pos(d, u)?, true);
            (v, t, None)
        }
        NodeKind::PolyPlane => {
            let (nx, nz) = (sub(sw, 10)?, sub(sh, 10)?);
            if nx.saturating_mul(nz) > MAX_TRIANGLES / 2 {
                return Err("Maya polyPlane exceeds triangle budget".into());
            }
            let (v, t) = plane_mesh(pos(w, u)?, pos(h, u)?, nx, nz);
            (v, t, Some([0.0, 1.0, 0.0]))
        }
        NodeKind::PolySphere => {
            let (v, t) = sphere_mesh(pos(r, u)?, sub(sh, 20)?, sub(sa, 20)?);
            (v, t, Some([0.0, 0.0, 1.0]))
        }
        NodeKind::PolyCylinder => {
            let (v, t) = cylinder_mesh(pos(r, u)?, pos(h, 2.0 * u)?, sub(sa, 20)?, true);
            (v, t, Some([0.0, 0.0, 1.0]))
        }
        NodeKind::PolyCone => {
            let (v, t) = cone_mesh(pos(r, u)?, 0.0, pos(h, 2.0 * u)?, sub(sa, 20)?, true);
            (v, t, Some([0.0, 0.0, 1.0]))
        }
        NodeKind::PolyTorus => {
            let (v, t) = torus_mesh(pos(r, u)?, pos(sr, 0.5 * u)?, sub(sa, 20)?, sub(sh, 20)?);
            (v, t, Some([0.0, 0.0, 1.0]))
        }
        _ => return Err("unsupported Maya primitive node".into()),
    };
    if let (Some(from), Some(to)) = (src_axis, normalize3(prim.axis.unwrap_or([0.0, 1.0, 0.0]))) {
        positions = align_axis(positions, from, to);
    }
    let faces = tris
        .into_iter()
        .map(|[a, b, c]| vec![a as usize, b as usize, c as usize])
        .collect();
    Ok(MeshData {
        positions,
        faces,
        generator: non_empty(&prim.name),
    })
}

fn align_axis(mut points: Vec<[f64; 3]>, from: [f64; 3], to: [f64; 3]) -> Vec<[f64; 3]> {
    let dot = dot3(from, to);
    if dot > 1.0 - 1e-12 {
        return points;
    }
    if dot < -1.0 + 1e-12 {
        let ortho = if from[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let k = normalize3(cross3(from, ortho)).unwrap_or([1.0, 0.0, 0.0]);
        for p in &mut points {
            let kd = dot3(k, *p) * 2.0;
            *p = [k[0] * kd - p[0], k[1] * kd - p[1], k[2] * kd - p[2]];
        }
        return points;
    }
    let (v, f) = (cross3(from, to), 1.0 / (1.0 + dot));
    for p in &mut points {
        let vp = cross3(v, *p);
        let vvp = cross3(v, vp);
        *p = [
            p[0] + vp[0] + vvp[0] * f,
            p[1] + vp[1] + vvp[1] * f,
            p[2] + vp[2] + vvp[2] * f,
        ];
    }
    points
}
