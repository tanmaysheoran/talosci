mod display_lists;
mod native_assembly;
mod native_display;
mod parasolid;
mod preview;
mod references;
mod streams;

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value};

use crate::formats::input::find;

use super::geom::{apply, det3};
use super::{Result, Scene, MAX_OBJECTS, MAX_TRIANGLES, MAX_VERTICES};

const NO_3D_ERR: &str = "no_3d_geometry: no supported SOLIDWORKS 3D geometry is available";
const FEATURE_TREE_WARNING: &str =
    "Cached display geometry is shown; the SOLIDWORKS parametric feature tree was not evaluated.";
const DEFAULT_COLOR: [f32; 3] = [0.75, 0.78, 0.82];
const MAX_PROPS: usize = 128;
const MAX_WARNINGS: usize = 128;

/// Extract a bounded static engineering scene from a SOLIDWORKS document.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    let extracted = streams::extract(bytes, streams::Mode::Scene)?;
    let drawing = extracted.drawing
        || extracted
            .display_streams
            .iter()
            .any(|(_, data)| data.starts_with(native_display::DRAWING_HEADER));
    let mut display_meshes = Vec::new();
    let (mut vertices, mut triangles) = (0, 0);
    for (name, data) in &extracted.display_streams {
        let meshes = if data.starts_with(native_display::HEADER) {
            if let Some(marker) = find(data, native_assembly::ASSEMBLY) {
                native_assembly::parse(name, data, marker).unwrap_or_default()
            } else {
                native_display::parse_part(name, data).unwrap_or_default()
            }
        } else if drawing {
            continue;
        } else {
            display_lists::parse_stream(name, data)
        };
        for mesh in meshes {
            vertices += mesh.vertices.len();
            triangles += mesh.triangles.len();
            if display_meshes.len() == MAX_OBJECTS
                || vertices > MAX_VERTICES
                || triangles > MAX_TRIANGLES
            {
                return Err(
                    "no_3d_geometry: SOLIDWORKS display geometry exceeds the scene limit".into(),
                );
            }
            display_meshes.push(mesh);
        }
    }
    if !display_meshes.is_empty() {
        return build_display_scene(&extracted, display_meshes).map_err(|error| {
            if error.starts_with("no_3d_geometry:") {
                error
            } else {
                format!("no_3d_geometry: {error}")
            }
        });
    }
    if drawing {
        return Err(NO_3D_ERR.into());
    }
    let (mut ps_warnings, mut ps_meshes) = (Vec::new(), Vec::new());
    for stream in &extracted.partition_streams {
        if let Some(mesh) = parasolid::parse_stream(&stream.0, &stream.1, &mut ps_warnings) {
            ps_meshes.push((stream.0.clone(), mesh));
        }
    }
    if !ps_meshes.is_empty() {
        return build_parasolid_scene(&extracted, ps_meshes, ps_warnings);
    }
    Err(NO_3D_ERR.into())
}

/// Extract an embedded preview PNG from a SOLIDWORKS document.
pub fn preview_png(bytes: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let extracted = streams::extract(bytes, streams::Mode::Preview)?;
    [extracted.preview_png, extracted.preview_dib]
        .iter()
        .flatten()
        .find_map(|preview| preview::decode(preview).ok())
        .ok_or_else(|| "SOLIDWORKS file contains no valid preview image".into())
}

/// Extract referenced relative part or sub-assembly names from a SOLIDWORKS assembly.
pub fn assembly_references(bytes: &[u8]) -> std::result::Result<Vec<String>, String> {
    references::extract(bytes)
}

fn build_display_scene(
    extracted: &streams::Extracted,
    meshes: Vec<display_lists::ParsedMesh>,
) -> Result<Value> {
    let mut scene =
        Scene::new("SOLIDWORKS cached display tessellation", Some("m")).with_up_axis("y");
    scene.warn(FEATURE_TREE_WARNING);
    let material = find_material(&extracted.custom_properties);
    let has_any_color = meshes.iter().any(|m| m.color.is_some());
    let mut used_ids = HashSet::new();
    for (idx, mesh) in meshes.into_iter().enumerate() {
        let first_tri = scene.triangle_count();
        let base = scene.vertex_count() as u32;
        let flip = det3(&mesh.transform) < 0.0;
        let color = has_any_color.then(|| mesh.color.unwrap_or(DEFAULT_COLOR));
        for pt in mesh.vertices {
            scene.vertex(apply(mesh.transform, pt), color)?;
        }
        for [a, b, c] in mesh.triangles {
            scene.triangle(if flip {
                [base + a, base + c, base + b]
            } else {
                [base + a, base + b, base + c]
            })?;
        }
        if scene.triangle_count() == first_tri {
            continue;
        }
        let name = clean_name(&mesh.name, &format!("SOLIDWORKS body {}", idx + 1));
        let id = unique_id(&name, idx, &mut used_ids);
        let mut props = base_props(extracted, &mesh.stream, idx);
        if flip {
            props.insert("mirrored_transform".into(), Value::Bool(true));
        }
        scene.object(id, name, first_tri, material.clone(), props)?;
    }
    if !scene.has_geometry() {
        return Err(NO_3D_ERR.into());
    }
    scene.finish()
}

fn build_parasolid_scene(
    extracted: &streams::Extracted,
    meshes: Vec<(String, parasolid::ParasolidMesh)>,
    warnings: Vec<String>,
) -> Result<Value> {
    let mut scene = Scene::new("SOLIDWORKS Parasolid XT geometry", Some("m")).with_up_axis("y");
    scene.warn(FEATURE_TREE_WARNING);
    for w in warnings.into_iter().take(MAX_WARNINGS.saturating_sub(1)) {
        scene.warn(cap(&w, 2048));
    }
    let material = find_material(&extracted.custom_properties);
    let mut used_ids = HashSet::new();
    for (idx, (stream_name, mesh)) in meshes.into_iter().enumerate() {
        let first_tri = scene.triangle_count();
        let base = scene.vertex_count() as u32;
        for pt in mesh.vertices {
            scene.vertex(pt, None)?;
        }
        for [a, b, c] in mesh.triangles {
            scene.triangle([base + a, base + b, base + c])?;
        }
        if scene.triangle_count() == first_tri {
            continue;
        }
        let name = clean_name(&mesh.name, &format!("SOLIDWORKS Parasolid {}", idx + 1));
        let id = unique_id(&name, idx, &mut used_ids);
        let mut props = base_props(extracted, &stream_name, idx);
        props.insert("source_format".into(), Value::String("parasolid_xt".into()));
        props.insert("body_count".into(), Value::from(mesh.body_count as u64));
        props.insert("lump_count".into(), Value::from(mesh.lump_count as u64));
        props.insert("shell_count".into(), Value::from(mesh.shell_count as u64));
        props.insert("face_count".into(), Value::from(mesh.face_count as u64));
        scene.object(id, name, first_tri, material.clone(), props)?;
    }
    if !scene.has_geometry() {
        return Err(NO_3D_ERR.into());
    }
    scene.finish()
}

fn find_material(custom: &BTreeMap<String, String>) -> Option<String> {
    custom
        .iter()
        .find(|(k, v)| k.eq_ignore_ascii_case("material") && !v.trim().is_empty())
        .map(|(_, v)| cap(v.trim(), 512))
}

fn base_props(ext: &streams::Extracted, stream: &str, idx: usize) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert("container".into(), Value::String(ext.container.into()));
    props.insert("stream".into(), Value::String(cap(stream, 512)));
    props.insert("body_index".into(), Value::from(idx as u64));
    props.insert("config_count".into(), Value::from(ext.config_count as u64));
    for (k, v) in &ext.custom_properties {
        if props.len() >= MAX_PROPS {
            break;
        }
        let key = cap(k, 512);
        if !key.is_empty() && !props.contains_key(&key) {
            props.insert(key, Value::String(cap(v, 4096)));
        }
    }
    props
}

fn cap(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn clean_name(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).take(512).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.into()
    } else {
        trimmed.into()
    }
}

fn unique_id(name: &str, idx: usize, used: &mut HashSet<String>) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(64)
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let cand = if slug.is_empty() {
        format!("sw_body_{idx}")
    } else {
        format!("sw_{idx}_{slug}")
    };
    if used.insert(cand.clone()) {
        cand
    } else {
        let fb = format!("sw_body_{idx}");
        used.insert(fb.clone());
        fb
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod native_tests;
