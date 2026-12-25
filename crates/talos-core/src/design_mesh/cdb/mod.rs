mod archive;
mod elements;
mod materials;
#[cfg(test)]
mod tests;

use self::archive::Archive;
use self::elements::{element_kind, face_triangles, faces, shape, Face};
use super::{Field, Result, Scene, MAX_INPUT};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const MAX_ELEMENT_OBJECTS: usize = 2_000;

fn emit_faces(
    archive: &Archive,
    group: &[Face],
    scene: &mut Scene,
    vertex_by_node: &mut BTreeMap<u32, u32>,
    source_ids: &mut Vec<u32>,
) -> Result<()> {
    for face in group {
        let element = &archive.elements[face.owner];
        let (triangles, count) = face_triangles(archive, element, *face)?;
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
    Ok(())
}

fn emit_per_element(
    archive: &Archive,
    boundary: &[Face],
    scene: &mut Scene,
    vertex_by_node: &mut BTreeMap<u32, u32>,
    source_ids: &mut Vec<u32>,
) -> Result<()> {
    for group in boundary.chunk_by(|a, b| a.owner == b.owner) {
        let element = &archive.elements[group[0].owner];
        let first = scene.triangle_count();
        emit_faces(archive, group, scene, vertex_by_node, source_ids)?;
        let spec = shape(element_kind(archive, element)?)?;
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
            ("element_kind".into(), json!(spec.name)),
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
            format!("{} {}", spec.name, element.id),
            first,
            Some(format!("Material {}", element.material)),
            properties,
        )?;
    }
    Ok(())
}

fn emit_grouped(
    archive: &Archive,
    boundary: &[Face],
    scene: &mut Scene,
    vertex_by_node: &mut BTreeMap<u32, u32>,
    source_ids: &mut Vec<u32>,
) -> Result<()> {
    let mut element_counts = BTreeMap::new();
    for element in &archive.elements {
        *element_counts
            .entry((element.material, element.type_id))
            .or_insert(0usize) += 1;
    }
    let mut groups: BTreeMap<(u32, u32), Vec<Face>> = BTreeMap::new();
    for &face in boundary {
        let element = &archive.elements[face.owner];
        groups
            .entry((element.material, element.type_id))
            .or_default()
            .push(face);
    }
    for ((material, type_id), group) in groups {
        let first = scene.triangle_count();
        emit_faces(archive, &group, scene, vertex_by_node, source_ids)?;
        let kind_id = archive
            .types
            .get(&type_id)
            .copied()
            .ok_or_else(|| format!("CDB has no ET definition for type {type_id}"))?;
        let spec = shape(kind_id)?;
        let mut properties = archive.materials.properties(material);
        properties.extend([
            ("type_id".into(), json!(type_id)),
            ("element_kind".into(), json!(spec.name)),
            ("material_id".into(), json!(material)),
            (
                "element_count".into(),
                json!(element_counts[&(material, type_id)]),
            ),
            ("archive_node_count".into(), json!(archive.nodes.len())),
            (
                "archive_element_count".into(),
                json!(archive.elements.len()),
            ),
        ]);
        scene.object(
            format!("material:{material}:type:{type_id}"),
            format!("{} mat {material} (type {type_id})", spec.name),
            first,
            Some(format!("Material {material}")),
            properties,
        )?;
    }
    Ok(())
}

/// Reconstruct the exterior of a bounded, static Ansys solid, shell, or plane CDB archive.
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
    )
    .with_up_axis("z");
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
    if archive.elements.len() > MAX_ELEMENT_OBJECTS {
        emit_grouped(
            &archive,
            &boundary,
            &mut scene,
            &mut vertex_by_node,
            &mut source_ids,
        )?;
    } else {
        emit_per_element(
            &archive,
            &boundary,
            &mut scene,
            &mut vertex_by_node,
            &mut source_ids,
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
