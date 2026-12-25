mod display_lists;
mod parasolid;
mod streams;

use std::collections::{BTreeMap, HashSet};
use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde_json::{Map, Value};

use crate::formats::container::compression::crc32;

use super::geom::{apply, det3};
use super::{Result, Scene};

const NO_3D_ERR: &str =
    "no_3d_geometry: SOLIDWORKS file contains no cached 3D tessellation or readable BRep";
const FEATURE_TREE_WARNING: &str =
    "Cached display geometry is shown; the SOLIDWORKS parametric feature tree was not evaluated.";
const DEFAULT_COLOR: [f32; 3] = [0.75, 0.78, 0.82];
const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_PROPS: usize = 128;
const MAX_WARNINGS: usize = 128;
const MAX_DIM: u32 = 2048;

/// Extract a bounded static engineering scene from a SOLIDWORKS document.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    let extracted = streams::extract(bytes, streams::Mode::Scene)?;
    let mut display_meshes = Vec::new();
    for stream in &extracted.display_streams {
        display_meshes.extend(display_lists::parse_stream(&stream.0, &stream.1));
    }
    if !display_meshes.is_empty() {
        return build_display_scene(&extracted, display_meshes);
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
    if let Some(ref png) = extracted.preview_png {
        if png.starts_with(PNG_SIG) && validate_png(png) {
            return Ok(png.clone());
        }
        if let Ok(converted) = dib_to_png(png) {
            return Ok(converted);
        }
    }
    if let Some(ref dib) = extracted.preview_dib {
        if dib.starts_with(PNG_SIG) && validate_png(dib) {
            return Ok(dib.clone());
        }
        return dib_to_png(dib);
    }
    Err("SOLIDWORKS file contains no valid preview image".into())
}

/// Extract referenced relative part or sub-assembly names from a SOLIDWORKS assembly.
pub fn assembly_references(bytes: &[u8]) -> std::result::Result<Vec<String>, String> {
    streams::extract_references(bytes)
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

fn validate_png(data: &[u8]) -> bool {
    if data.len() > streams::MAX_PREVIEW_BYTES || data.len() < 33 || !data.starts_with(PNG_SIG) {
        return false;
    }
    let (mut pos, mut ihdr, mut idat) = (8usize, false, false);
    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let Some(end) = pos.checked_add(8).and_then(|s| s.checked_add(len)) else {
            return false;
        };
        let Some(next) = end.checked_add(4) else {
            return false;
        };
        if next > data.len() {
            return false;
        }
        let sum = u32::from_be_bytes([data[end], data[end + 1], data[end + 2], data[end + 3]]);
        if crc32(&data[pos + 4..end]) != sum {
            return false;
        }
        if !ihdr {
            if kind != b"IHDR" || len != 13 {
                return false;
            }
            let w =
                u32::from_be_bytes([data[pos + 8], data[pos + 9], data[pos + 10], data[pos + 11]]);
            let h = u32::from_be_bytes([
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            if w == 0 || h == 0 || w > 16_384 || h > 16_384 {
                return false;
            }
            ihdr = true;
        } else if kind == b"IDAT" {
            idat = true;
        } else if kind == b"IEND" {
            return len == 0 && idat && next == data.len();
        }
        pos = next;
    }
    false
}

fn dib_to_png(raw: &[u8]) -> Result<Vec<u8>> {
    let u32_le = |o: usize| u32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
    let i32_le = |o: usize| i32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
    let u16_le = |o: usize| u16::from_le_bytes([raw[o], raw[o + 1]]);
    let (hdr, px) = if raw.starts_with(b"BM") && raw.len() >= 54 {
        (14usize, u32_le(10) as usize)
    } else if raw.len() >= 40 {
        (0usize, 40usize)
    } else {
        return Err("preview image is not a supported BMP or DIB".into());
    };
    if hdr + 40 > raw.len() || u32_le(hdr) != 40 {
        return Err("unsupported DIB header size".into());
    }
    let (wi, hi, planes, bpp, comp) = (
        i32_le(hdr + 4),
        i32_le(hdr + 8),
        u16_le(hdr + 12),
        u16_le(hdr + 14),
        u32_le(hdr + 16),
    );
    if wi <= 0 || hi == 0 || planes != 1 || comp != 0 || !matches!(bpp, 24 | 32) {
        return Err("unsupported BMP/DIB format".into());
    }
    let (w, h, top_down) = (wi as u32, hi.unsigned_abs(), hi < 0);
    if w > MAX_DIM || h > MAX_DIM {
        return Err("BMP/DIB dimensions out of range".into());
    }
    let step = usize::from(bpp / 8);
    let stride = (w as usize * step).next_multiple_of(4);
    let need = stride.checked_mul(h as usize).ok_or("BMP size overflow")?;
    if px < hdr + 40 || px.checked_add(need).is_none_or(|e| e > raw.len()) {
        return Err("BMP/DIB pixel buffer is truncated".into());
    }
    let mut scanlines = Vec::with_capacity(h as usize * (1 + w as usize * 3));
    for y in 0..h as usize {
        let sy = if top_down { y } else { h as usize - 1 - y };
        let row = &raw[px + sy * stride..];
        scanlines.push(0u8);
        for x in 0..w as usize {
            scanlines.extend_from_slice(&[row[x * step + 2], row[x * step + 1], row[x * step]]);
        }
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&scanlines).map_err(|e| e.to_string())?;
    let idat = enc.finish().map_err(|e| e.to_string())?;
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = PNG_SIG.to_vec();
    put_chunk(&mut png, b"IHDR", &ihdr);
    put_chunk(&mut png, b"IDAT", &idat);
    put_chunk(&mut png, b"IEND", &[]);
    if png.len() > streams::MAX_PREVIEW_BYTES {
        return Err("encoded preview PNG exceeds 8 MiB limit".into());
    }
    Ok(png)
}

fn put_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let sum = crc32(&out[start..]);
    out.extend_from_slice(&sum.to_be_bytes());
}

#[cfg(test)]
mod tests;
