use super::iff::{read_f32_be, read_f64_be, read_i32_be, read_u32_be};
use super::nodes::Document;
use super::{primitive_mesh, Result, MAX_TRIANGLES, MAX_VERTICES};
use std::collections::BTreeMap;

const MAX_FACE_EDGES: usize = 128;

pub(super) struct MeshData {
    pub positions: Vec<[f64; 3]>,
    pub faces: Vec<Vec<usize>>,
    pub generator: Option<String>,
}

pub(super) fn decode_mesh(doc: &Document<'_>, node_idx: usize) -> Result<Option<MeshData>> {
    let (mut verts, mut tweaks, mut edges, mut face_blobs) =
        (BTreeMap::new(), Vec::new(), BTreeMap::new(), Vec::new());
    for chunk in &doc.nodes[node_idx].geom_chunks {
        let (attr, body) = if &chunk.tag == b"CMP#" {
            let Some((a, b)) = split_cmp(chunk.body) else {
                continue;
            };
            (a, b)
        } else {
            ("", chunk.body)
        };
        match (&chunk.tag, attr) {
            (b"VTBF" | b"VRTS", _) | (b"CMP#", "vt" | "vrts") => {
                let (s, items) = decode_vec3_list(body)?;
                verts.extend(items.into_iter().enumerate().map(|(o, p)| (s + o, p)));
            }
            (b"PNTS", _) | (b"CMP#", "pnts" | "pt") => {
                let (s, items) = decode_vec3_list(body)?;
                tweaks.extend(items.into_iter().enumerate().map(|(o, d)| (s + o, d)));
            }
            (b"EDGE", _) | (b"CMP#", "ed" | "edge") => decode_edges_into(body, &mut edges)?,
            (b"FACE" | b"POLY", _) => face_blobs.push((&chunk.tag, body)),
            (b"CMP#", "fc" | "face") => face_blobs.push((b"FACE", body)),
            _ => {}
        }
    }
    if verts.is_empty() && face_blobs.is_empty() {
        return doc
            .prim_of_mesh
            .get(&node_idx)
            .map(|&p| primitive_mesh(&doc.nodes[p], doc.header.units))
            .transpose();
    }
    if verts.is_empty() || face_blobs.is_empty() {
        return Err("incomplete Maya mesh topology".into());
    }
    let mut positions = contiguous(verts)?;
    for (idx, d) in tweaks {
        if let Some(p) = positions.get_mut(idx) {
            *p = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
        }
    }
    let edge_list = if edges.is_empty() {
        Vec::new()
    } else {
        contiguous(edges)?
    };
    let mut faces = Vec::new();
    for (tag, blob) in face_blobs {
        let mut parsed = decode_faces(tag, blob, &edge_list, positions.len())?;
        if faces.len() + parsed.len() > MAX_TRIANGLES {
            return Err("Maya mesh exceeds triangle budget".into());
        }
        faces.append(&mut parsed);
    }
    Ok((!faces.is_empty()).then_some(MeshData {
        positions,
        faces,
        generator: None,
    }))
}

fn split_cmp(body: &[u8]) -> Option<(&str, &[u8])> {
    let nul = body.iter().position(|&b| b == 0)?;
    let attr = std::str::from_utf8(&body[..nul]).ok()?;
    let rest = body.get(nul + 1..)?;
    let tagged = |b: &[u8]| b.starts_with(b"FLT3") || b.starts_with(b"DBL3");
    let ranged = |b: &[u8]| {
        range_header(b).is_some_and(|(s, e, r)| {
            [8usize, 12, 24]
                .iter()
                .any(|&w| r.len() == (e - s + 1).saturating_mul(w))
        })
    };
    let payload = if !tagged(rest) && rest.len() > 1 && rest[0] < 0x20 {
        let tail = &rest[1..];
        if tagged(tail) || ranged(tail) || !ranged(rest) {
            tail
        } else {
            rest
        }
    } else {
        rest
    };
    Some((attr, payload))
}

fn range_header(bytes: &[u8]) -> Option<(usize, usize, &[u8])> {
    if bytes.len() < 8 {
        return None;
    }
    let (s, e) = (
        read_u32_be(&bytes[0..4]) as usize,
        read_u32_be(&bytes[4..8]) as usize,
    );
    (e >= s && e < MAX_VERTICES).then_some((s, e, &bytes[8..]))
}

fn decode_vec3_list(bytes: &[u8]) -> Result<(usize, Vec<[f64; 3]>)> {
    let (start, body, forced_f64) = if let Some(rest) = bytes.strip_prefix(b"DBL3") {
        (0, rest, Some(true))
    } else if let Some(rest) = bytes.strip_prefix(b"FLT3") {
        (0, rest, Some(false))
    } else if let Some((s, e, rest)) = range_header(bytes) {
        let n = e - s + 1;
        if rest.len() == n.saturating_mul(24) {
            (s, rest, Some(true))
        } else if rest.len() == n.saturating_mul(12) {
            (s, rest, Some(false))
        } else {
            (0, bytes, None)
        }
    } else {
        (0, bytes, None)
    };
    let sane32 = |b: &[u8]| {
        b.chunks_exact(4).all(|x| {
            let v = read_f32_be(x);
            v.is_finite() && (v == 0.0 || !v.is_subnormal())
        })
    };
    let sane64 = |b: &[u8]| {
        b.chunks_exact(8).all(|x| {
            let v = read_f64_be(x);
            v.is_finite() && (v == 0.0 || !v.is_subnormal())
        })
    };
    let use_f64 = match forced_f64 {
        Some(v) => v,
        None if body.len() % 12 == 0 && body.len() % 24 != 0 => false,
        None if body.len() % 24 == 0 => !sane32(body) && sane64(body),
        None => return Err("Maya vertex buffer has invalid byte length".into()),
    };
    let stride = if use_f64 { 24 } else { 12 };
    if body.len() % stride != 0 || start.saturating_add(body.len() / stride) > MAX_VERTICES {
        return Err("Maya vertex buffer is misaligned or exceeds budget".into());
    }
    let mut out = Vec::with_capacity(body.len() / stride);
    for c in body.chunks_exact(stride) {
        let p = if use_f64 {
            [
                read_f64_be(&c[0..8]),
                read_f64_be(&c[8..16]),
                read_f64_be(&c[16..24]),
            ]
        } else {
            [
                f64::from(read_f32_be(&c[0..4])),
                f64::from(read_f32_be(&c[4..8])),
                f64::from(read_f32_be(&c[8..12])),
            ]
        };
        if p.iter().any(|v| !v.is_finite()) {
            return Err("non-finite vertex coordinate in Maya mesh".into());
        }
        out.push(p);
    }
    Ok((start, out))
}

fn decode_edges_into(bytes: &[u8], target: &mut BTreeMap<usize, [usize; 2]>) -> Result<()> {
    let pair_ok = |b: &[u8]| {
        b.chunks_exact(8).all(|c| {
            let (a, d) = (read_i32_be(&c[0..4]), read_i32_be(&c[4..8]));
            a >= 0 && d >= 0 && a != d && (a as usize) < MAX_VERTICES && (d as usize) < MAX_VERTICES
        })
    };
    let triple_ok = |c: &[u8]| {
        let (a, b, f) = (
            read_i32_be(&c[0..4]),
            read_i32_be(&c[4..8]),
            read_i32_be(&c[8..12]),
        );
        a >= 0 && b >= 0 && a != b && (f == 0 || f == 1)
    };
    let (start, body, stride) = match range_header(bytes) {
        Some((s, e, r)) if r.len() == (e - s + 1).saturating_mul(12) => (s, r, 12usize),
        _ if bytes.len() % 12 == 0
            && (bytes.len() % 8 != 0 || bytes.chunks_exact(12).all(triple_ok)) =>
        {
            (0, bytes, 12)
        }
        _ if bytes.len() % 8 == 0 && pair_ok(bytes) => (0, bytes, 8),
        Some((s, e, r)) if r.len() == (e - s + 1).saturating_mul(8) => (s, r, 8),
        _ => return Err("Maya edge buffer has invalid byte length".into()),
    };
    if start.saturating_add(body.len() / stride) > MAX_VERTICES {
        return Err("Maya edge buffer exceeds budget".into());
    }
    for (o, c) in body.chunks_exact(stride).enumerate() {
        let (a, b) = (read_i32_be(&c[0..4]), read_i32_be(&c[4..8]));
        if a < 0 || b < 0 || a == b {
            return Err("invalid vertex index in Maya edge buffer".into());
        }
        target.insert(start + o, [a as usize, b as usize]);
    }
    Ok(())
}

fn contiguous<T>(rows: BTreeMap<usize, T>) -> Result<Vec<T>> {
    rows.into_iter()
        .enumerate()
        .map(|(ord, (id, row))| {
            (ord == id)
                .then_some(row)
                .ok_or_else(|| "sparse Maya mesh topology".into())
        })
        .collect()
}

fn decode_faces(
    tag: &[u8; 4],
    bytes: &[u8],
    edges: &[[usize; 2]],
    verts: usize,
) -> Result<Vec<Vec<usize>>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let use_edges = tag != b"POLY" && !edges.is_empty();
    if matches!(bytes[0], b'f' | b'h' | b'm') {
        return decode_face_records(bytes, edges, verts, use_edges, true);
    }
    if bytes.len() >= 8 && read_u32_be(&bytes[0..4]) == 0 {
        let (_, _, rest) = range_header(bytes).ok_or("invalid Maya face range header")?;
        let tagged = rest
            .first()
            .is_some_and(|b| matches!(b, b'f' | b'h' | b'm'));
        return decode_face_records(rest, edges, verts, use_edges, tagged);
    }
    match decode_face_records(bytes, edges, verts, use_edges, false) {
        Ok(faces) => Ok(faces),
        Err(err) => range_header(bytes)
            .and_then(|(s, e, r)| {
                decode_face_records(r, edges, verts, use_edges, false)
                    .ok()
                    .filter(|f| f.len() == e - s + 1)
            })
            .ok_or(err),
    }
}

fn take_slice<'a>(body: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8]> {
    let end = at
        .checked_add(n)
        .filter(|&e| e <= body.len())
        .ok_or("truncated Maya face record")?;
    let out = &body[*at..end];
    *at = end;
    Ok(out)
}

fn decode_face_records(
    body: &[u8],
    edges: &[[usize; 2]],
    verts: usize,
    use_edges: bool,
    tagged: bool,
) -> Result<Vec<Vec<usize>>> {
    let (mut at, mut faces) = (0usize, Vec::new());
    while at < body.len() {
        if tagged {
            let code = take_slice(body, &mut at, 1)?[0];
            if code == b'h' {
                return Err("Maya polygons with holes were omitted".into());
            } else if code == b'm' {
                let sub = take_slice(body, &mut at, 1)?[0];
                if matches!(sub, b'u' | b'c') {
                    take_slice(body, &mut at, 4)?;
                }
                let n = read_u32_be(take_slice(body, &mut at, 4)?) as usize;
                take_slice(
                    body,
                    &mut at,
                    n.checked_mul(4).ok_or("Maya polyFaces overflow")?,
                )?;
                continue;
            } else if code != b'f' {
                return Err("unknown Maya polyFaces tag".into());
            }
        }
        let count = read_u32_be(take_slice(body, &mut at, 4)?) as usize;
        if !(3..=MAX_FACE_EDGES).contains(&count) {
            return Err("invalid Maya face vertex count".into());
        }
        let raw = take_slice(
            body,
            &mut at,
            count.checked_mul(4).ok_or("Maya face overflow")?,
        )?;
        faces.push(parse_loop(raw, count, edges, verts, use_edges)?);
        if faces.len() > MAX_TRIANGLES {
            return Err("Maya face count exceeds triangle budget".into());
        }
    }
    Ok(faces)
}

fn parse_loop(
    raw: &[u8],
    count: usize,
    edges: &[[usize; 2]],
    verts: usize,
    use_edges: bool,
) -> Result<Vec<usize>> {
    if !use_edges {
        let mut ring = Vec::with_capacity(count);
        for item in raw.chunks_exact(4) {
            let idx = read_u32_be(item) as usize;
            if idx >= verts {
                return Err("Maya face references an out-of-bounds vertex".into());
            }
            ring.push(idx);
        }
        return Ok(ring);
    }
    let mut pairs = Vec::with_capacity(count);
    for item in raw.chunks_exact(4) {
        let link = read_i32_be(item);
        let &[a, b] = edges
            .get(if link < 0 { !link } else { link } as usize)
            .ok_or("Maya face refers to an absent edge")?;
        if a == b || a >= verts || b >= verts {
            return Err("Maya edge has invalid endpoints".into());
        }
        pairs.push(if link < 0 { [b, a] } else { [a, b] });
    }
    if (0..pairs.len()).any(|i| pairs[i][1] != pairs[(i + 1) % pairs.len()][0]) {
        return Err("Maya polygon edges do not form a closed ring".into());
    }
    Ok(pairs.into_iter().map(|p| p[0]).collect())
}
