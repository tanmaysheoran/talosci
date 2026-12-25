use std::collections::HashMap;

use serde_json::{Map, Value};

use super::super::geom::{
    apply, box_mesh, cone_mesh, cylinder_mesh, det3, sphere_mesh, torus_mesh, Mat4,
};
use super::super::{Scene, MAX_INPUT, MAX_TRIANGLES, MAX_VERTICES};
use super::document::{format_stop, trim_text, FcDocument, FcObject};
use crate::formats::container::zip::Archive;
use crate::formats::input::{Budget, Limits};

const MAX_COLOR_LIST: usize = 65_536;
pub(super) const MAX_WARNINGS: usize = 128;

pub(super) struct BmsMesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

pub(super) fn archive_limits() -> Limits {
    Limits {
        input_bytes: MAX_INPUT as u64,
        expanded_bytes: 64 << 20,
        member_bytes: 32 << 20,
        archive_entries: 4096,
        ..Limits::default()
    }
}

pub(super) fn parse_bms(bytes: &[u8]) -> Result<BmsMesh, String> {
    let (header_len, num_points, num_facets) = detect_header(bytes)?;
    if num_points == 0 || num_facets == 0 {
        return Err("MeshKernel.bms contains no mesh geometry".into());
    }
    if num_points > MAX_VERTICES || num_facets > MAX_TRIANGLES {
        return Err("MeshKernel.bms exceeds vertex or triangle limits".into());
    }
    let mut pos = header_len;
    let mut vertices = Vec::with_capacity(num_points);
    for _ in 0..num_points {
        let p = [
            read_f32(bytes, &mut pos)?,
            read_f32(bytes, &mut pos)?,
            read_f32(bytes, &mut pos)?,
        ];
        if p.iter().any(|v| !v.is_finite()) {
            return Err("MeshKernel.bms contains non-finite vertex coordinate".into());
        }
        vertices.push(p.map(f64::from));
    }
    let mut triangles = Vec::with_capacity(num_facets);
    for _ in 0..num_facets {
        let tri = [
            read_u32(bytes, &mut pos)?,
            read_u32(bytes, &mut pos)?,
            read_u32(bytes, &mut pos)?,
        ];
        pos = pos
            .checked_add(12)
            .filter(|&e| e <= bytes.len())
            .ok_or("MeshKernel.bms is truncated")?;
        if tri.iter().any(|&i| i as usize >= num_points) {
            return Err("MeshKernel.bms facet index out of range".into());
        }
        triangles.push(tri);
    }
    Ok(BmsMesh {
        vertices,
        triangles,
    })
}

pub(super) fn parse_color_list(bytes: &[u8]) -> Result<Vec<[f32; 3]>, String> {
    if bytes.len() < 4 {
        return Err("DiffuseColor list is truncated".into());
    }
    let count = u32_at(bytes, 0) as usize;
    if count > MAX_COLOR_LIST {
        return Err("DiffuseColor list exceeds limit".into());
    }
    let end = count
        .checked_mul(4)
        .and_then(|n| n.checked_add(4))
        .filter(|&e| e <= bytes.len())
        .ok_or("DiffuseColor list is truncated")?;
    Ok(bytes[4..end]
        .chunks_exact(4)
        .map(|c| unpack_rgba(u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
        .collect())
}

pub(super) fn unpack_rgba(v: u32) -> [f32; 3] {
    [
        ((v >> 24) & 0xff) as f32 / 255.0,
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
    ]
}

pub(super) fn emit_raw(
    scene: &mut Scene,
    vs: &[[f64; 3]],
    ts: &[[u32; 3]],
    mat: Mat4,
    rev: bool,
    col: [f32; 3],
) -> Result<(), String> {
    let map: Vec<u32> = vs
        .iter()
        .map(|&p| scene.vertex(apply(mat, p), Some(col)))
        .collect::<Result<_, _>>()?;
    let flip = rev ^ (det3(&mat) < 0.0);
    for &[a, b, c] in ts {
        let [i0, i1, i2] = [map[a as usize], map[b as usize], map[c as usize]];
        scene.triangle(if flip { [i0, i2, i1] } else { [i0, i1, i2] })?;
    }
    Ok(())
}

pub(super) fn obj_props(doc: &FcDocument, obj: &FcObject, src: Option<&str>) -> Map<String, Value> {
    let mut p = Map::new();
    for (k, v) in [
        ("object_name", Some(obj.name.as_str())),
        (
            "object_type",
            (!obj.kind.is_empty()).then_some(obj.kind.as_str()),
        ),
        ("schema_version", doc.schema_version.as_deref()),
        ("program_version", doc.program_version.as_deref()),
        ("source_member", src),
    ] {
        if let Some(val) = v {
            p.insert(k.into(), trim_text(val).into());
        }
    }
    p
}

#[allow(clippy::too_many_arguments)]
pub(super) fn get_cached<'c, T>(
    archive: &Archive<'_>,
    budget: &mut Budget<'_>,
    cache: &'c mut HashMap<String, Option<T>>,
    scene: &mut Scene,
    warn_count: &mut usize,
    name: &str,
    label: &str,
    parse: impl FnOnce(Vec<u8>) -> Result<T, String>,
) -> Option<&'c T> {
    if !cache.contains_key(name) {
        let res = archive
            .file(name)
            .ok_or_else(|| format!("missing member '{name}'"))
            .and_then(|m| archive.read(m, budget).map_err(|s| format_stop(&s)))
            .and_then(parse);
        if let Err(e) = &res {
            push_warn(
                scene,
                warn_count,
                &format!("FreeCAD {label} '{name}' skipped: {e}"),
            );
        }
        cache.insert(name.to_string(), res.ok());
    }
    cache.get(name).and_then(Option::as_ref)
}

pub(super) fn push_warn(scene: &mut Scene, count: &mut usize, msg: &str) {
    if *count < MAX_WARNINGS {
        scene.warn(msg.chars().take(2048).collect::<String>());
        *count += 1;
    }
}

pub(super) type PrimMesh = (Vec<[f64; 3]>, Vec<[u32; 3]>, bool);

pub(super) fn fallback_primitive(kind: &str, params: &HashMap<String, f64>) -> Option<PrimMesh> {
    let p = |k: &str, d: f64| params.get(k).copied().unwrap_or(d);
    let ok = |v: f64| v.is_finite() && v > 0.0;
    let w = |(v, t), pt| (v, t, pt);
    match kind {
        "Part::Box" => {
            let (l, wi, h) = (p("Length", 10.0), p("Width", 10.0), p("Height", 10.0));
            (ok(l) && ok(wi) && ok(h)).then(|| w(box_mesh(l, wi, h, false), false))
        }
        "Part::Cylinder" => {
            let (r, h) = (p("Radius", 2.0), p("Height", 10.0));
            (ok(r) && ok(h)).then(|| w(cylinder_mesh(r, h, 32, false), p("Angle", 360.0) < 359.999))
        }
        "Part::Cone" => {
            let (r1, r2, h) = (p("Radius1", 2.0), p("Radius2", 4.0), p("Height", 10.0));
            let v = r1.is_finite()
                && r2.is_finite()
                && r1 >= 0.0
                && r2 >= 0.0
                && (r1 > 0.0 || r2 > 0.0)
                && ok(h);
            v.then(|| w(cone_mesh(r1, r2, h, 32, false), p("Angle", 360.0) < 359.999))
        }
        "Part::Sphere" => {
            let pt = p("Angle1", -90.0) > -89.999
                || p("Angle2", 90.0) < 89.999
                || p("Angle3", 360.0) < 359.999;
            let r = p("Radius", 5.0);
            ok(r).then(|| w(sphere_mesh(r, 16, 32), pt))
        }
        "Part::Torus" => {
            let pt = p("Angle1", -180.0) > -179.999
                || p("Angle2", 180.0) < 179.999
                || p("Angle3", 360.0) < 359.999;
            let (r1, r2) = (p("Radius1", 10.0), p("Radius2", 2.0));
            (ok(r1) && ok(r2)).then(|| w(torus_mesh(r1, r2, 32, 16), pt))
        }
        _ => None,
    }
}

fn detect_header(bytes: &[u8]) -> Result<(usize, usize, usize), String> {
    if bytes.len() < 8 {
        return Err("MeshKernel.bms header is truncated".into());
    }
    let total = bytes.len() as u64;
    let (p0, f0) = (u32_at(bytes, 0) as u64, u32_at(bytes, 4) as u64);
    if matches_payload(total, 8, p0, f0) {
        return Ok((8, p0 as usize, f0 as usize));
    }
    if bytes.len() >= 12 {
        let (p1, f1) = (u32_at(bytes, 4) as u64, u32_at(bytes, 8) as u64);
        if matches_payload(total, 12, p1, f1) {
            return Ok((12, p1 as usize, f1 as usize));
        }
        if matches_payload(total, 12, p0, f0) {
            return Ok((12, p0 as usize, f0 as usize));
        }
    }
    Err("MeshKernel.bms has unrecognized or corrupted header length".into())
}

fn matches_payload(total: u64, header: u64, points: u64, facets: u64) -> bool {
    points
        .checked_mul(12)
        .and_then(|v| facets.checked_mul(24).and_then(|f| v.checked_add(f)))
        .and_then(|v| v.checked_add(header))
        .is_some_and(|body| total == body || body.checked_add(24) == Some(total))
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let end = pos
        .checked_add(4)
        .filter(|&e| e <= bytes.len())
        .ok_or("MeshKernel.bms is truncated")?;
    let val = u32_at(bytes, *pos);
    *pos = end;
    Ok(val)
}

fn read_f32(bytes: &[u8], pos: &mut usize) -> Result<f32, String> {
    read_u32(bytes, pos).map(f32::from_bits)
}
