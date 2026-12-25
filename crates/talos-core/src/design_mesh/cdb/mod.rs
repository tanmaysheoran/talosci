mod archive;
mod materials;

use self::archive::{Archive, Element};
use super::{Field, Result, Scene, MAX_INPUT};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const HEX_FACES: &[[usize; 4]] = &[
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [1, 2, 6, 5],
    [2, 3, 7, 6],
    [3, 0, 4, 7],
];
const TET_FACES: &[[usize; 4]] = &[[0, 2, 1, 4], [0, 1, 3, 4], [1, 2, 3, 4], [2, 0, 3, 4]];

struct Shape {
    name: &'static str,
    source_nodes: usize,
    corner_count: usize,
    faces: &'static [[usize; 4]],
}

fn shape(kind: u32) -> Result<Shape> {
    let (name, source_nodes, corner_count, faces) = match kind {
        185 => ("SOLID185", 8, 8, HEX_FACES),
        186 => ("SOLID186", 20, 8, HEX_FACES),
        187 => ("SOLID187", 10, 4, TET_FACES),
        _ => return Err(format!("unsupported CDB element kind {kind}")),
    };
    Ok(Shape {
        name,
        source_nodes,
        corner_count,
        faces,
    })
}

#[derive(Clone, Copy)]
struct Face {
    nodes: [u32; 4],
    owner: usize,
}

fn faces(archive: &Archive, scene: &mut Scene) -> Result<Vec<Face>> {
    let mut incidence = BTreeMap::new();
    for (owner, element) in archive.elements.iter().enumerate() {
        let kind = kind(archive, element)?;
        let shape = shape(kind)?;
        let node_ids: BTreeSet<_> = element.node_ids.iter().copied().collect();
        if element.node_ids.len() != shape.source_nodes || node_ids.len() != shape.source_nodes {
            return Err(format!(
                "unsupported degenerate or incorrect {} connectivity for element {}",
                shape.name, element.id
            ));
        }
        if shape.source_nodes != shape.corner_count {
            scene.warn("Quadratic solid faces are linearized at the corner nodes; midside curvature is omitted.");
        }
        for face in shape.faces {
            let nodes = face.map(|index| {
                if index < shape.corner_count {
                    element.node_ids[index]
                } else {
                    0
                }
            });
            let mut key = nodes;
            key.sort_unstable();
            let entry = incidence.entry(key).or_insert((Face { nodes, owner }, 0));
            entry.1 += 1;
            if entry.1 > 2 {
                return Err("CDB solid faces have non-manifold incidence".into());
            }
        }
    }
    let mut boundary: Vec<_> = incidence
        .into_values()
        .filter_map(|(face, count)| (count == 1).then_some(face))
        .collect();
    boundary.sort_unstable_by_key(|face| (face.owner, face.nodes));
    Ok(boundary)
}

fn kind(archive: &Archive, element: &Element) -> Result<u32> {
    archive.types.get(&element.type_id).copied().ok_or_else(|| {
        format!(
            "CDB element {} has no ET definition for type {}",
            element.id, element.type_id
        )
    })
}

fn face_triangles(
    archive: &Archive,
    owner: &Element,
    face: Face,
) -> Result<([[u32; 3]; 2], usize)> {
    let [a, b, c, d] = face.nodes;
    let count = if d == 0 { 1 } else { 2 };
    let mut triangles = [[a, b, c], [a, c, d]];
    let kind = shape(kind(archive, owner)?)?;
    let center: [f64; 3] = std::array::from_fn(|axis| {
        owner.node_ids[..kind.corner_count]
            .iter()
            .map(|node_id| archive.nodes[node_id][axis] / kind.corner_count as f64)
            .sum()
    });
    for triangle in &mut triangles[..count] {
        let [a, b, c] = triangle.map(|id| archive.nodes[&id]);
        let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let orientation: f64 = (0..3).map(|i| normal[i] * (a[i] - center[i])).sum();
        if !orientation.is_finite() || orientation == 0.0 {
            return Err(format!(
                "degenerate CDB exterior face on element {}",
                owner.id
            ));
        }
        if orientation < 0.0 {
            triangle.swap(1, 2);
        }
    }
    Ok((triangles, count))
}

/// Reconstruct the exterior of a bounded, static Ansys solid CDB archive.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    if bytes.len() > MAX_INPUT
        || !bytes.is_ascii()
        || bytes
            .iter()
            .any(|byte| byte.is_ascii_control() && !matches!(byte, b'\r' | b'\n' | b'\t'))
    {
        return Err("unsupported CDB input: expected a bounded ASCII archive".into());
    }
    let archive = Archive::parse(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)?;
    let mut scene = Scene::new(
        "Ansys CDB: static exterior from NBLOCK, EBLOCK and ET",
        archive.units,
    );
    if archive.units.is_none() {
        scene.warn("The archive does not declare recognized length units.");
    }
    if archive.materials.unevaluated {
        scene.warn("Material properties show recorded first samples only; tables and expressions are not evaluated.");
    }
    scene.warn(
        "Solver commands and result calculations are not evaluated; this is the archived mesh.",
    );
    let boundary = faces(&archive, &mut scene)?;
    let mut vertex_by_node = BTreeMap::new();
    let mut source_ids = Vec::new();
    for group in boundary.chunk_by(|a, b| a.owner == b.owner) {
        let element = &archive.elements[group[0].owner];
        let first = scene.triangle_count();
        for face in group {
            let (triangles, count) = face_triangles(&archive, element, *face)?;
            for triangle in &triangles[..count] {
                let mut indices = [0; 3];
                for (index, &node) in triangle.iter().enumerate() {
                    indices[index] = if let Some(&vertex) = vertex_by_node.get(&node) {
                        vertex
                    } else {
                        let vertex = scene.vertex(archive.nodes[&node], None)?;
                        vertex_by_node.insert(node, vertex);
                        source_ids.push(node);
                        vertex
                    };
                }
                scene.triangle(indices)?;
            }
        }
        let shape = shape(kind(&archive, element)?)?;
        let node_ids = element
            .node_ids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let mut properties = archive.materials.properties(element.material);
        properties.extend([
            ("element_id".into(), json!(element.id)),
            ("type_id".into(), json!(element.type_id)),
            ("element_kind".into(), json!(shape.name)),
            ("material_id".into(), json!(element.material)),
            ("node_count".into(), json!(element.node_ids.len())),
            ("node_ids".into(), json!(node_ids)),
            ("archive_node_count".into(), json!(archive.nodes.len())),
            (
                "archive_element_count".into(),
                json!(archive.elements.len()),
            ),
        ]);
        scene.object(
            format!("element:{}", element.id),
            format!("{} {}", shape.name, element.id),
            first,
            Some(format!("Material {}", element.material)),
            properties,
        )?;
    }
    scene.fields.push(Field {
        name: "Node ID",
        unit: None,
        association: "vertex",
        values: source_ids,
    });
    scene.finish()
}
