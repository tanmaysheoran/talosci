use std::collections::{HashMap, HashSet};

use crate::formats::input::find;

use super::super::geom::{
    apply, cone_mesh, cross3, cylinder_mesh, normalize3, sphere_mesh, sub3, torus_mesh,
    triangulate_ring, Mat4,
};
use super::super::{MAX_TRIANGLES, MAX_VERTICES};

const MAX_ENTITIES: usize = 65_536;
const MAX_FINS_PER_LOOP: usize = 4_096;
const MAX_TEXT_SCAN: usize = 16 << 20;
const XT_MARKERS: &[&[u8]] = &[b"**ABCDEFGHIJKLMNOPQRSTUVWXYZ", b"**PARASOLID", b"SCH_"];

pub(super) struct ParasolidMesh {
    pub(super) name: String,
    pub(super) vertices: Vec<[f64; 3]>,
    pub(super) triangles: Vec<[u32; 3]>,
    pub(super) body_count: usize,
    pub(super) shell_count: usize,
    pub(super) lump_count: usize,
    pub(super) face_count: usize,
}

#[derive(Default)]
struct XtStore {
    bodies: usize,
    lumps: usize,
    shells: usize,
    points: HashMap<u32, [f64; 3]>,
    vertices: HashMap<u32, u32>,
    edges: HashMap<u32, (u32, u32)>,
    fins: HashMap<u32, (u32, u32, bool)>,
    loops: HashMap<u32, u32>,
    faces: Vec<(u32, u32, bool)>,
    surfaces: HashMap<u32, Surface>,
}

enum Surface {
    Plane,
    Cylinder([f64; 3], [f64; 3], f64, f64),
    Cone([f64; 3], [f64; 3], f64, f64, f64),
    Sphere([f64; 3], f64),
    Torus([f64; 3], [f64; 3], f64, f64),
}

pub(super) fn parse_stream(
    stream_name: &str,
    data: &[u8],
    warnings: &mut Vec<String>,
) -> Option<ParasolidMesh> {
    let start = XT_MARKERS.iter().filter_map(|m| find(data, m)).min()?;
    let slice = &data[start..data.len().min(start + MAX_TEXT_SCAN)];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let text = std::str::from_utf8(&slice[..end]).ok()?;
    let store = parse_entities(text);
    if store.faces.is_empty() {
        return None;
    }
    let (mut vertices, mut triangles, mut skipped) = (Vec::new(), Vec::new(), 0usize);
    for &(first_loop, surface_id, forward) in &store.faces {
        if vertices.len() >= MAX_VERTICES || triangles.len() >= MAX_TRIANGLES {
            warnings.push("Parasolid XT geometry reached scene limits.".into());
            break;
        }
        let ring = store.extract_face_loop(first_loop);
        let surf = store.surfaces.get(&surface_id);
        let added = if ring.len() >= 3 && matches!(surf, None | Some(Surface::Plane)) {
            triangulate_ring(&ring).ok().and_then(|tris| {
                let ok = vertices.len() + ring.len() <= MAX_VERTICES
                    && triangles.len() + tris.len() <= MAX_TRIANGLES;
                ok.then(|| {
                    let b = vertices.len() as u32;
                    vertices.extend_from_slice(&ring);
                    triangles.extend(tris.into_iter().map(|[x, y, z]| {
                        if forward {
                            [b + x as u32, b + y as u32, b + z as u32]
                        } else {
                            [b + x as u32, b + z as u32, b + y as u32]
                        }
                    }));
                })
            })
        } else if ring.is_empty() {
            surf.and_then(emit_surface).and_then(|(sv, st)| {
                let ok = vertices.len() + sv.len() <= MAX_VERTICES
                    && triangles.len() + st.len() <= MAX_TRIANGLES;
                ok.then(|| {
                    let b = vertices.len() as u32;
                    vertices.extend(sv);
                    triangles.extend(st.into_iter().map(|[x, y, z]| [b + x, b + y, b + z]));
                })
            })
        } else {
            None
        };
        if added.is_none() {
            skipped += 1;
        }
    }
    if skipped > 0 {
        warnings.push(format!(
            "Skipped {skipped} Parasolid XT face(s) without planar loops or bounded analytical surfaces."
        ));
    }
    if triangles.is_empty() {
        return None;
    }
    Some(ParasolidMesh {
        name: format!("Parasolid {stream_name}"),
        vertices,
        triangles,
        body_count: store.bodies,
        shell_count: store.shells,
        lump_count: store.lumps,
        face_count: store.faces.len(),
    })
}

fn parse_entities(text: &str) -> XtStore {
    let mut store = XtStore::default();
    let mut in_body = !text.contains("**END_OF_HEADER**");
    let mut count = 0usize;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("**END_OF_HEADER**") {
            in_body = true;
            continue;
        }
        if line.starts_with("**END_OF_TRANSMIT**") || line.starts_with("**END**") {
            break;
        }
        if !in_body || line.starts_with("**") || line.starts_with("SCH_") || line.starts_with(':') {
            continue;
        }
        if count >= MAX_ENTITIES {
            break;
        }
        let tok: Vec<&str> = line
            .split_whitespace()
            .map(|t| t.trim_end_matches(';'))
            .filter(|t| !t.is_empty())
            .collect();
        if tok.len() < 2 {
            continue;
        }
        let (Ok(idx), Ok(kind)) = (tok[0].parse::<u32>(), tok[1].parse::<u32>()) else {
            continue;
        };
        if idx == 0 {
            continue;
        }
        let rest = &tok[2..];
        match kind {
            9 => store.bodies += 1,
            10 => store.lumps += 1,
            11 => store.shells += 1,
            12 => store.faces.push((
                p_u32(rest, 0).unwrap_or(0),
                p_u32(rest, 1).unwrap_or(0),
                p_sense(rest.get(2).copied()),
            )),
            13 => {
                if let Some(fin) = p_u32(rest, 0) {
                    store.loops.insert(idx, fin);
                }
            }
            14 => {
                if let (Some(v0), Some(v1)) = (p_u32(rest, 0), p_u32(rest, 1)) {
                    store.edges.insert(idx, (v0, v1));
                }
            }
            15 => {
                if let (Some(e), Some(n)) = (p_u32(rest, 0), p_u32(rest, 1)) {
                    store
                        .fins
                        .insert(idx, (e, n, p_sense(rest.get(2).copied())));
                }
            }
            16 => {
                if let Some(pt) = p_u32(rest, 0) {
                    store.vertices.insert(idx, pt);
                }
            }
            29 => {
                let vals: Vec<f64> = rest
                    .iter()
                    .filter_map(|t| t.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && (*v as f32).is_finite())
                    .collect();
                if vals.len() >= 3 {
                    store.points.insert(
                        idx,
                        [
                            vals[vals.len() - 3],
                            vals[vals.len() - 2],
                            vals[vals.len() - 1],
                        ],
                    );
                }
            }
            50 => {
                store.surfaces.insert(idx, Surface::Plane);
            }
            51..=54 => {
                if let Some(s) = parse_surface(kind, rest) {
                    store.surfaces.insert(idx, s);
                }
            }
            _ => continue,
        }
        count += 1;
    }
    store
}

fn p_u32(t: &[&str], i: usize) -> Option<u32> {
    t.get(i)?.parse().ok()
}

fn p_f64(t: &[&str], i: usize) -> Option<f64> {
    let v = t.get(i)?.parse::<f64>().ok()?;
    (v.is_finite() && (v as f32).is_finite()).then_some(v)
}

fn p_vec3(t: &[&str], i: usize) -> Option<[f64; 3]> {
    Some([p_f64(t, i)?, p_f64(t, i + 1)?, p_f64(t, i + 2)?])
}

fn p_sense(tok: Option<&str>) -> bool {
    !matches!(tok, Some("0" | "-1" | "-" | "F" | "f" | "false"))
}

fn parse_surface(kind: u32, t: &[&str]) -> Option<Surface> {
    match kind {
        51 => {
            let (orig, axis, r) = (p_vec3(t, 0)?, p_vec3(t, 3)?, p_f64(t, 6)?);
            let h = p_f64(t, 7).unwrap_or(r * 2.0);
            (r > 0.0 && r <= 1e4 && h > 0.0 && h <= 1e4)
                .then_some(Surface::Cylinder(orig, axis, r, h))
        }
        52 => {
            let (orig, axis, r1, r2) = (p_vec3(t, 0)?, p_vec3(t, 3)?, p_f64(t, 6)?, p_f64(t, 7)?);
            let h = p_f64(t, 8).unwrap_or(r1.max(r2) * 2.0);
            (r1 >= 0.0 && r2 >= 0.0 && (r1 > 0.0 || r2 > 0.0) && h > 0.0 && h <= 1e4)
                .then_some(Surface::Cone(orig, axis, r1, r2, h))
        }
        53 => {
            let (center, r) = (p_vec3(t, 0)?, p_f64(t, 3)?);
            (r > 0.0 && r <= 1e4).then_some(Surface::Sphere(center, r))
        }
        54 => {
            let (center, axis, maj, min) =
                (p_vec3(t, 0)?, p_vec3(t, 3)?, p_f64(t, 6)?, p_f64(t, 7)?);
            (maj > 0.0 && min > 0.0 && maj <= 1e4 && min <= 1e4)
                .then_some(Surface::Torus(center, axis, maj, min))
        }
        _ => None,
    }
}

impl XtStore {
    fn extract_face_loop(&self, first_loop: u32) -> Vec<[f64; 3]> {
        let Some(&start_fin) = self.loops.get(&first_loop) else {
            return Vec::new();
        };
        let (mut ring, mut visited, mut cur) = (Vec::<[f64; 3]>::new(), HashSet::new(), start_fin);
        for _ in 0..MAX_FINS_PER_LOOP {
            if cur == 0 || !visited.insert(cur) {
                break;
            }
            let Some(&(edge, next, forward)) = self.fins.get(&cur) else {
                break;
            };
            if let Some(&(v0, v1)) = self.edges.get(&edge) {
                let vid = if forward { v0 } else { v1 };
                if let Some(&pt) = self.vertices.get(&vid).and_then(|pid| self.points.get(pid)) {
                    let dup = ring.last().is_some_and(|p| near(pt, *p));
                    if !dup {
                        ring.push(pt);
                    }
                }
            }
            cur = next;
            if cur == start_fin {
                break;
            }
        }
        if ring.len() > 2 && near(*ring.last().unwrap(), ring[0]) {
            ring.pop();
        }
        ring
    }
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    let d = sub3(a, b);
    d[0].abs() <= 1e-12 && d[1].abs() <= 1e-12 && d[2].abs() <= 1e-12
}

fn orient_from_z(origin: [f64; 3], axis: [f64; 3]) -> Mat4 {
    let Some(z) = normalize3(axis) else {
        return [
            [1.0, 0.0, 0.0, origin[0]],
            [0.0, 1.0, 0.0, origin[1]],
            [0.0, 0.0, 1.0, origin[2]],
            [0.0, 0.0, 0.0, 1.0],
        ];
    };
    let helper = if z[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = normalize3(cross3(helper, z)).unwrap_or([1.0, 0.0, 0.0]);
    let y = cross3(z, x);
    [
        [x[0], y[0], z[0], origin[0]],
        [x[1], y[1], z[1], origin[1]],
        [x[2], y[2], z[2], origin[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

type SurfaceMesh = (Vec<[f64; 3]>, Vec<[u32; 3]>);

fn emit_surface(surf: &Surface) -> Option<SurfaceMesh> {
    let ((verts, tris), m) = match *surf {
        Surface::Plane => return None,
        Surface::Sphere(c, r) => (sphere_mesh(r, 8, 16), orient_from_z(c, [0.0, 0.0, 1.0])),
        Surface::Cylinder(o, a, r, h) => (cylinder_mesh(r, h, 16, true), orient_from_z(o, a)),
        Surface::Cone(o, a, r1, r2, h) => (cone_mesh(r1, r2, h, 16, true), orient_from_z(o, a)),
        Surface::Torus(c, a, maj, min) => (torus_mesh(maj, min, 16, 10), orient_from_z(c, a)),
    };
    Some((verts.into_iter().map(|p| apply(m, p)).collect(), tris))
}
