mod archive;
mod asm_brep;
mod asm_surfaces;
mod mesh_blobs;
mod ogs_archive;
mod ogs_mesh;
mod ogs_package;
mod ogs_protein;
mod ogs_world;
mod preview;
mod sab_tokenizer;

#[cfg(test)]
mod ogs_packed_tests;
#[cfg(test)]
mod ogs_tests;
#[cfg(test)]
mod test_builders;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use self::archive::{BlobKind, ExtractedArchive};
use super::{Scene, MAX_INPUT};

const PROVENANCE: &str = "Autodesk Fusion ShapeManager BRep and embedded meshes";
const TIMELINE_WARNING: &str =
    "Parametric Fusion timeline, joints, and cloud references are not evaluated; showing stored BRep and mesh bodies.";
const DEFAULT_COLOR: [f32; 3] = [0.72, 0.75, 0.78];

struct PendingBody {
    id: String,
    name: String,
    positions: Vec<[f64; 3]>,
    colors: Vec<Option<[f32; 3]>>,
    triangles: Vec<[u32; 3]>,
    properties: Map<String, Value>,
}

/// Extract a bounded static engineering scene from an Autodesk Fusion `.f3d` or `.f3z` archive.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    if bytes.len() > MAX_INPUT {
        return Err("Fusion archive exceeds the 32 MiB input limit".into());
    }
    match ogs_archive::scene(bytes) {
        Some(Ok(scene)) => Ok(scene),
        Some(Err(cache_error)) => legacy_scene(bytes).map_err(|error| {
            format!("no_3d_geometry: Fusion display cache unavailable ({cache_error}); {error}")
        }),
        None => legacy_scene(bytes),
    }
}

fn legacy_scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    let extracted = archive::extract_archive(bytes)?;
    let (bodies, units, warnings) = collect_bodies(&extracted)?;
    if bodies.is_empty() {
        return Err("no_3d_geometry: Fusion archive contains no 3D BRep or mesh bodies".into());
    }
    let has_any_color = bodies
        .iter()
        .any(|body| body.colors.iter().any(Option::is_some));
    let mut scene = Scene::new(PROVENANCE, Some(units)).with_up_axis("y");
    scene.warn(TIMELINE_WARNING);
    for w in warnings {
        scene.warn(w);
    }
    let mut used_ids = BTreeSet::new();
    for body in bodies {
        let first_tri = scene.triangle_count();
        let base_vertex = scene.vertex_count();
        for (&pos, &col) in body.positions.iter().zip(body.colors.iter()) {
            let color = if has_any_color {
                Some(col.unwrap_or(DEFAULT_COLOR))
            } else {
                None
            };
            scene.vertex(pos, color)?;
        }
        for [a, b, c] in body.triangles {
            let max_v = body.positions.len();
            if (a as usize) >= max_v || (b as usize) >= max_v || (c as usize) >= max_v {
                return Err("Fusion mesh index out of bounds".into());
            }
            scene.triangle([
                (base_vertex + a as usize) as u32,
                (base_vertex + b as usize) as u32,
                (base_vertex + c as usize) as u32,
            ])?;
        }
        let id = unique_id(&mut used_ids, &body.id);
        let name = truncate_chars(&body.name, 512);
        scene.object(id, name, first_tri, None, body.properties)?;
    }
    if !scene.has_geometry() {
        return Err("no_3d_geometry: Fusion archive contains no 3D BRep or mesh bodies".into());
    }
    scene.finish()
}

/// Extract a verified preview PNG from an Autodesk Fusion `.f3d` or `.f3z` archive.
pub fn preview_png(bytes: &[u8]) -> std::result::Result<Vec<u8>, String> {
    if bytes.len() > MAX_INPUT {
        return Err("Fusion archive exceeds the 32 MiB input limit".into());
    }
    preview::extract_preview_png(bytes)
}

fn collect_bodies(
    extracted: &ExtractedArchive,
) -> std::result::Result<(Vec<PendingBody>, &'static str, Vec<String>), String> {
    let mut bodies = Vec::new();
    let mut warnings = Vec::new();
    let mut detected_units: Option<&'static str> = None;
    let guids_joined = join_guids(&extracted.component_guids);
    for blob in &extracted.blobs {
        let stem = blob_stem(&blob.path);
        match blob.kind {
            BlobKind::Sab | BlobKind::SabHistory => {
                if !asm_brep::has_sab_magic(&blob.data) {
                    if blob.kind == BlobKind::SabHistory {
                        warnings.push(format!(
                            "Skipped unrecognized ShapeManager history blob {}.",
                            truncate_chars(&blob.path, 120)
                        ));
                        continue;
                    }
                    return Err(format!("unrecognized SAB header in {}", blob.path));
                }
                let parsed = asm_brep::parse_sab(&blob.data)?;
                if detected_units.is_none() {
                    detected_units = parsed.unit_name;
                }
                for (idx, body) in parsed.bodies.into_iter().enumerate() {
                    let mut props = Map::new();
                    props.insert("source".into(), Value::String("asm_brep".into()));
                    props.insert(
                        "blob_path".into(),
                        Value::String(truncate_chars(&blob.path, 4096)),
                    );
                    if !blob.design.is_empty() {
                        props.insert(
                            "design".into(),
                            Value::String(truncate_chars(&blob.design, 4096)),
                        );
                    }
                    if let Some(ref kernel) = parsed.kernel {
                        props.insert("kernel".into(), Value::String(truncate_chars(kernel, 4096)));
                    }
                    if !body.surface_types.is_empty() {
                        props.insert(
                            "surfaces".into(),
                            Value::String(truncate_chars(&body.surface_types.join(", "), 4096)),
                        );
                    }
                    if !extracted.component_guids.is_empty() {
                        props.insert(
                            "component_count".into(),
                            Value::from(extracted.component_guids.len() as u64),
                        );
                        props.insert(
                            "component_guids".into(),
                            Value::String(guids_joined.clone()),
                        );
                    }
                    let id = make_id(&blob.design, &blob.path, &format!("body-{idx}"));
                    let name = if idx == 0 {
                        stem.clone()
                    } else {
                        format!("{stem} Body {idx}")
                    };
                    bodies.push(PendingBody {
                        id,
                        name,
                        positions: body.positions,
                        colors: body.colors,
                        triangles: body.triangles,
                        properties: props,
                    });
                }
            }
            BlobKind::Tsm | BlobKind::Stl | BlobKind::Obj => {
                let (source, mesh) = match blob.kind {
                    BlobKind::Tsm => ("tspline_tsm", mesh_blobs::parse_tsm(&blob.data)?),
                    BlobKind::Stl => ("embedded_stl", mesh_blobs::parse_stl(&blob.data)?),
                    BlobKind::Obj => ("embedded_obj", mesh_blobs::parse_obj(&blob.data)?),
                    _ => unreachable!(),
                };
                if mesh.triangles.is_empty() {
                    continue;
                }
                let mut props = Map::new();
                props.insert("source".into(), Value::String(source.into()));
                props.insert(
                    "blob_path".into(),
                    Value::String(truncate_chars(&blob.path, 4096)),
                );
                if !blob.design.is_empty() {
                    props.insert(
                        "design".into(),
                        Value::String(truncate_chars(&blob.design, 4096)),
                    );
                }
                let count = mesh.positions.len();
                let id = make_id(&blob.design, &blob.path, "mesh-0");
                bodies.push(PendingBody {
                    id,
                    name: stem,
                    positions: mesh.positions,
                    colors: vec![None; count],
                    triangles: mesh.triangles,
                    properties: props,
                });
            }
        }
    }
    Ok((bodies, detected_units.unwrap_or("cm"), warnings))
}

fn make_id(design: &str, path: &str, suffix: &str) -> String {
    if design.is_empty() {
        format!("{path}::{suffix}")
    } else {
        format!("{design}::{path}::{suffix}")
    }
}

fn blob_stem(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    if stem.is_empty() {
        "Body".into()
    } else {
        stem.to_owned()
    }
}

fn join_guids(guids: &[String]) -> String {
    truncate_chars(&guids.join(","), 4096)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn unique_id(used: &mut BTreeSet<String>, raw: &str) -> String {
    let base = truncate_chars(if raw.is_empty() { "fusion-body" } else { raw }, 512);
    if used.insert(base.clone()) {
        return base;
    }
    let mut seq = 1usize;
    loop {
        let suffix = format!("-{seq}");
        let stem = truncate_chars(&base, 512usize.saturating_sub(suffix.len()));
        let candidate = format!("{stem}{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        seq += 1;
    }
}
