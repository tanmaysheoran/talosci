use super::super::geom::{apply, det3, dot3, Mat4, IDENTITY};
use super::super::{Result, MAX_TRIANGLES, MAX_VERTICES};
use super::asm_surfaces::{
    dist3, push_distinct, sample_ellipse, tessellate_cone, tessellate_fallback, tessellate_plane,
    tessellate_sphere, tessellate_torus, tri_normal,
};
use super::sab_tokenizer::{self, Record, Token};
use std::collections::BTreeSet;

const MAX_CHAIN: usize = 4096;
const MAX_ATTRIB_HOPS: usize = 128;

pub(super) struct BrepBody {
    pub(super) positions: Vec<[f64; 3]>,
    pub(super) colors: Vec<Option<[f32; 3]>>,
    pub(super) triangles: Vec<[u32; 3]>,
    pub(super) surface_types: Vec<String>,
}

pub(super) struct BrepResult {
    pub(super) kernel: Option<String>,
    pub(super) unit_name: Option<&'static str>,
    pub(super) bodies: Vec<BrepBody>,
}

pub(super) fn has_sab_magic(bytes: &[u8]) -> bool {
    sab_tokenizer::has_sab_magic(bytes)
}

pub(super) fn parse_sab(bytes: &[u8]) -> Result<BrepResult> {
    let sab = sab_tokenizer::tokenize(bytes)?;
    let count = sab.records.len();
    for rec in &sab.records {
        for tok in &rec.tokens {
            if let Token::Ref(Some(id)) = *tok {
                if id >= count {
                    return Err(format!(
                        "out-of-range entity reference {id} (records: {count})"
                    ));
                }
            }
        }
    }
    let mut bodies = Vec::new();
    for (idx, rec) in sab.records.iter().enumerate() {
        if rec.head == "body" {
            let body = build_body(&sab.records, idx)?;
            if !body.triangles.is_empty() {
                bodies.push(body);
            }
        }
    }
    Ok(BrepResult {
        kernel: sab.kernel,
        unit_name: sab.unit_name,
        bodies,
    })
}

fn build_body(records: &[Record], body_idx: usize) -> Result<BrepBody> {
    let body_rec = &records[body_idx];
    let body_color = read_color(records, body_rec.ref_at(0))?;
    let transform = find_kind_ref(records, body_rec, "transform")
        .map(|id| read_transform(&records[id]))
        .transpose()?
        .unwrap_or(IDENTITY);
    let det = det3(&transform);
    if !det.is_finite() {
        return Err("non-finite body transform determinant".into());
    }
    let flip_xform = det < 0.0;
    let mut out = BrepBody {
        positions: Vec::new(),
        colors: Vec::new(),
        triangles: Vec::new(),
        surface_types: Vec::new(),
    };
    let Some(first_lump) = typed_ref_at(records, body_idx, 1, "lump") else {
        return Ok(out);
    };
    let mut surface_set = BTreeSet::new();
    for lump_id in walk_list(records, first_lump, 1, "lump")? {
        let Some(first_shell) = typed_ref_at(records, lump_id, 2, "shell") else {
            continue;
        };
        for shell_id in walk_list(records, first_shell, 1, "shell")? {
            let first_face = typed_ref_at(records, shell_id, 3, "face")
                .or_else(|| typed_ref_at(records, shell_id, 2, "face"));
            let Some(first_face) = first_face else {
                continue;
            };
            for face_id in walk_list(records, first_face, 1, "face")? {
                tessellate_face(
                    records,
                    face_id,
                    body_color,
                    transform,
                    flip_xform,
                    &mut out,
                    &mut surface_set,
                )?;
            }
        }
    }
    out.surface_types = surface_set.into_iter().collect();
    Ok(out)
}

fn tessellate_face(
    records: &[Record],
    face_id: usize,
    body_color: Option<[f32; 3]>,
    transform: Mat4,
    flip_xform: bool,
    out: &mut BrepBody,
    surface_set: &mut BTreeSet<String>,
) -> Result<()> {
    let face_rec = &records[face_id];
    let color = read_color(records, face_rec.ref_at(0))?.or(body_color);
    let reversed = face_rec.sense_reversed();
    let Some(surf_id) = find_suffix_ref(records, face_rec, 5, "surface") else {
        return Ok(());
    };
    let surf_rec = &records[surf_id];
    surface_set.insert(surf_rec.head.clone());
    let mut loops = Vec::new();
    if let Some(first_loop) = typed_ref_at(records, face_id, 2, "loop") {
        for loop_id in walk_list(records, first_loop, 1, "loop")? {
            let pts = sample_loop(records, loop_id)?;
            if pts.len() >= 3 {
                loops.push(pts);
            }
        }
    }
    let (verts, mut tris, expected) = match surf_rec.head.as_str() {
        "plane-surface" => tessellate_plane(surf_rec, &loops, reversed)?,
        "cone-surface" => tessellate_cone(surf_rec, &loops, reversed)?,
        "sphere-surface" => tessellate_sphere(surf_rec, reversed)?,
        "torus-surface" => tessellate_torus(surf_rec, reversed)?,
        _ => tessellate_fallback(&loops, reversed),
    };
    if tris.is_empty() {
        return Ok(());
    }
    for (tri, exp) in tris.iter_mut().zip(expected) {
        if (dot3(tri_normal(&verts, *tri), exp) < 0.0) ^ flip_xform {
            tri.swap(1, 2);
        }
    }
    let base = out.positions.len();
    if base + verts.len() > MAX_VERTICES || out.triangles.len() + tris.len() > MAX_TRIANGLES {
        return Err("BRep tessellation exceeded scene geometry limits".into());
    }
    for p in verts {
        let tp = apply(transform, p);
        if tp
            .iter()
            .any(|&v| !v.is_finite() || !(v as f32).is_finite())
        {
            return Err("non-finite transformed BRep vertex".into());
        }
        out.positions.push(tp);
        out.colors.push(color);
    }
    out.triangles.extend(
        tris.into_iter()
            .map(|[a, b, c]| [(base + a) as u32, (base + b) as u32, (base + c) as u32]),
    );
    Ok(())
}

fn sample_loop(records: &[Record], loop_id: usize) -> Result<Vec<[f64; 3]>> {
    let Some(start) = typed_ref_at(records, loop_id, 2, "coedge") else {
        return Ok(Vec::new());
    };
    let (mut visited, mut cur, mut pts) = (BTreeSet::new(), start, Vec::new());
    loop {
        if visited.len() >= MAX_CHAIN {
            return Err("coedge loop exceeds 4096 entries".into());
        }
        if !visited.insert(cur) {
            return Err("cyclic coedge chain detected".into());
        }
        sample_coedge(records, cur, &mut pts)?;
        let Some(next) = typed_ref_at(records, cur, 1, "coedge") else {
            break;
        };
        if next == start {
            break;
        }
        cur = next;
    }
    while pts.len() > 1 && dist3(pts[0], *pts.last().unwrap()) <= 1e-10 {
        pts.pop();
    }
    Ok(pts)
}

fn sample_coedge(records: &[Record], coedge_id: usize, pts: &mut Vec<[f64; 3]>) -> Result<()> {
    let ce = &records[coedge_id];
    let ce_rev = ce.sense_reversed();
    let Some(edge_id) =
        typed_ref_at(records, coedge_id, 4, "edge").or_else(|| find_kind_ref(records, ce, "edge"))
    else {
        return Ok(());
    };
    let edge = &records[edge_id];
    let vp = |slot: usize| -> Result<Option<[f64; 3]>> {
        let Some(vid) = typed_ref_at(records, edge_id, slot, "vertex") else {
            return Ok(None);
        };
        let pid = typed_ref_at(records, vid, 2, "point")
            .or_else(|| find_kind_ref(records, &records[vid], "point"));
        let Some(pid) = pid else {
            return Ok(None);
        };
        Ok(records[pid].vec3s()?.first().copied())
    };
    let (p_start, p_end) = (vp(1)?, vp(2)?);
    let (p0, p1) = if ce_rev {
        (p_end, p_start)
    } else {
        (p_start, p_end)
    };
    let forward = !(ce_rev ^ edge.sense_reversed());
    if let Some(cid) = find_suffix_ref(records, edge, 4, "curve") {
        if records[cid].head == "ellipse-curve" {
            return sample_ellipse(&records[cid], p0, p1, forward, pts);
        }
    }
    if let Some(a) = p0 {
        push_distinct(pts, a);
    }
    if let Some(b) = p1 {
        push_distinct(pts, b);
    }
    Ok(())
}

fn read_transform(rec: &Record) -> Result<Mat4> {
    let vecs = rec.vec3s()?;
    let (r0, r1, r2, t, scale) = if vecs.len() >= 4 {
        let s = rec.finite_floats()?.first().copied().unwrap_or(1.0);
        (vecs[0], vecs[1], vecs[2], vecs[3], s)
    } else {
        let fs = rec.finite_floats()?;
        if fs.len() < 12 {
            return Err("transform record missing matrix entries".into());
        }
        let s = fs.get(12).copied().unwrap_or(1.0);
        (
            [fs[0], fs[1], fs[2]],
            [fs[3], fs[4], fs[5]],
            [fs[6], fs[7], fs[8]],
            [fs[9], fs[10], fs[11]],
            s,
        )
    };
    if !scale.is_finite() || scale.abs() <= 0.0 {
        return Err("invalid transform scale".into());
    }
    Ok([
        [r0[0] * scale, r0[1] * scale, r0[2] * scale, t[0]],
        [r1[0] * scale, r1[1] * scale, r1[2] * scale, t[1]],
        [r2[0] * scale, r2[1] * scale, r2[2] * scale, t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

fn read_color(records: &[Record], start: Option<usize>) -> Result<Option<[f32; 3]>> {
    let Some(mut cur) = start else {
        return Ok(None);
    };
    let mut seen = BTreeSet::new();
    while seen.len() < MAX_ATTRIB_HOPS {
        if !seen.insert(cur) {
            return Err("cyclic attrib chain detected".into());
        }
        let rec = &records[cur];
        if rec.kind.contains("rgb_color")
            || rec.kind.contains("colour")
            || rec.kind.contains("color")
        {
            let rgb = rec.vec3s()?.first().copied().or_else(|| {
                let fs = rec.finite_floats().ok()?;
                (fs.len() >= 3).then_some([fs[0], fs[1], fs[2]])
            });
            if let Some([r, g, b]) = rgb {
                if (0.0..=1.0).contains(&r) && (0.0..=1.0).contains(&g) && (0.0..=1.0).contains(&b)
                {
                    return Ok(Some([r as f32, g as f32, b as f32]));
                }
            }
        }
        match rec.ref_at(0) {
            Some(next) => cur = next,
            None => break,
        }
    }
    Ok(None)
}

fn walk_list(records: &[Record], start: usize, next_idx: usize, kind: &str) -> Result<Vec<usize>> {
    let (mut out, mut seen, mut cur) = (Vec::new(), BTreeSet::new(), start);
    loop {
        if seen.len() >= MAX_CHAIN {
            return Err(format!("{kind} chain exceeds limit"));
        }
        if !seen.insert(cur) {
            return Err(format!("cyclic {kind} chain detected"));
        }
        out.push(cur);
        match typed_ref_at(records, cur, next_idx, kind) {
            Some(next) => cur = next,
            None => break,
        }
    }
    Ok(out)
}

fn typed_ref_at(records: &[Record], rec_id: usize, slot: usize, head: &str) -> Option<usize> {
    records[rec_id]
        .ref_at(slot)
        .filter(|&id| records[id].head == head)
}

fn find_kind_ref(records: &[Record], rec: &Record, head: &str) -> Option<usize> {
    rec.refs().flatten().find(|&id| records[id].head == head)
}

fn find_suffix_ref(records: &[Record], rec: &Record, slot: usize, suffix: &str) -> Option<usize> {
    rec.ref_at(slot)
        .filter(|&id| records[id].head.ends_with(suffix))
        .or_else(|| {
            rec.refs()
                .flatten()
                .find(|&id| records[id].head.ends_with(suffix))
        })
}
