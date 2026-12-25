use super::super::super::geom::{apply, det3, triangulate_ring, Mat4};
use super::super::super::{Result, Scene, MAX_TRIANGLES};
use super::super::nodes::Document;
use super::super::{non_empty, resolve_shading};
use super::{decode_mesh, OMITTED_HOLES_ERROR};
use serde_json::{json, Map};
use std::collections::HashMap;

pub(in crate::design_mesh::maya_binary) fn emit_mesh(
    doc: &Document<'_>,
    node_idx: usize,
    world: Mat4,
    unique_id: String,
    scene: &mut Scene,
) -> Result<bool> {
    let data = match decode_mesh(doc, node_idx) {
        Ok(Some(data)) => data,
        Ok(None) => return Ok(false),
        Err(error) if error == OMITTED_HOLES_ERROR => return Ok(false),
        Err(error) => return Err(error),
    };
    let node = &doc.nodes[node_idx];
    let (color, material, shader_name, group_name) = resolve_shading(doc, node_idx);
    let (source_vertices, source_faces) = (data.positions.len(), data.faces.len());
    let world_points: Vec<[f64; 3]> = data
        .positions
        .iter()
        .map(|&point| apply(world, point))
        .collect();
    if world_points
        .iter()
        .flatten()
        .any(|&value| !(value as f32).is_finite())
    {
        return Err("non-finite Maya world vertex coordinate".into());
    }

    let remaining = MAX_TRIANGLES.saturating_sub(scene.triangle_count());
    let flip = det3(&world) < 0.0;
    let mut triangles = Vec::new();
    for face in &data.faces {
        let ring: Vec<[f64; 3]> = face.iter().map(|&index| world_points[index]).collect();
        let face_triangles = match triangulate_ring(&ring) {
            Ok(triangles) => triangles,
            Err(_) => return Ok(false),
        };
        let total = triangles
            .len()
            .checked_add(face_triangles.len())
            .ok_or("Maya scene triangle budget overflow")?;
        if total > remaining {
            return Err("Maya scene triangle budget exceeded".into());
        }
        for [a, b, c] in face_triangles {
            triangles.push(if flip {
                [face[a], face[c], face[b]]
            } else {
                [face[a], face[b], face[c]]
            });
        }
    }
    if triangles.is_empty() {
        return Ok(false);
    }

    let first_triangle = scene.triangle_count();
    let mut mapped = HashMap::new();
    for triangle in triangles {
        let mut output = [0u32; 3];
        for corner in 0..3 {
            output[corner] = match mapped.get(&triangle[corner]) {
                Some(&id) => id,
                None => {
                    let id = scene.vertex(world_points[triangle[corner]], Some(color))?;
                    mapped.insert(triangle[corner], id);
                    id
                }
            };
        }
        scene.triangle(output)?;
    }
    let mut properties = Map::new();
    if let Some(version) = doc.header.version.as_deref() {
        properties.insert("maya_version".into(), json!(version));
    }
    properties.insert("dag_path".into(), json!(node.dag_path));
    properties.insert("node_type".into(), json!("mesh"));
    properties.insert("source_vertices".into(), json!(source_vertices));
    properties.insert("source_faces".into(), json!(source_faces));
    if let Some(name) = shader_name {
        properties.insert("shader".into(), json!(name));
    }
    if let Some(name) = group_name {
        properties.insert("shading_group".into(), json!(name));
    }
    if let Some(generator) = data.generator {
        properties.insert("generator".into(), json!(generator));
    }
    let name = non_empty(&node.name).unwrap_or_else(|| "mesh".into());
    scene.object(unique_id, name, first_triangle, material, properties)?;
    Ok(true)
}
