use super::super::geom::{det3, Mat4, IDENTITY};
use super::super::{MAX_OBJECTS, MAX_TRIANGLES, MAX_VERTICES};

const SWDL_MAGIC: &[u8; 4] = b"SWDL";
const MFC_TAGS: &[&[u8]] = &[
    b"moFaceTessellation_c",
    b"moBodyTessellation_c",
    b"moDisplayList_c",
    b"moTriStrip_c",
    b"moVertexBuffer_c",
    b"FaceTessellations",
];
const FLAG_NORMALS: u16 = 0x0001;
const FLAG_COLOR: u16 = 0x0002;
const FLAG_MAT_F64: u16 = 0x0004;
const FLAG_MAT_F32: u16 = 0x0008;
const FLAG_TRI_STRIP: u16 = 0x0010;
const FLAG_INDEX_U16: u16 = 0x0020;

pub(super) struct ParsedMesh {
    pub(super) name: String,
    pub(super) stream: String,
    pub(super) transform: Mat4,
    pub(super) color: Option<[f32; 3]>,
    pub(super) vertices: Vec<[f64; 3]>,
    pub(super) triangles: Vec<[u32; 3]>,
}

pub(super) fn parse_stream(stream_name: &str, data: &[u8]) -> Vec<ParsedMesh> {
    let structured = decode_structured(stream_name, data);
    if structured.is_empty() {
        scan_geometric_blocks(stream_name, data)
    } else {
        structured
    }
}

fn push_mesh(out: &mut Vec<ParsedMesh>, tv: &mut usize, tt: &mut usize, m: ParsedMesh) -> bool {
    let ok = *tv + m.vertices.len() <= MAX_VERTICES && *tt + m.triangles.len() <= MAX_TRIANGLES;
    if ok {
        *tv += m.vertices.len();
        *tt += m.triangles.len();
        out.push(m);
    }
    ok
}

fn decode_structured(stream: &str, data: &[u8]) -> Vec<ParsedMesh> {
    let (mut out, mut tv, mut tt, mut pos) = (Vec::new(), 0, 0, 0);
    while pos + 4 <= data.len() && out.len() < MAX_OBJECTS {
        let (hit, step) = if &data[pos..pos + 4] == SWDL_MAGIC {
            (parse_swdl(stream, data, pos + 4, false), 4)
        } else {
            let mfc = MFC_TAGS.iter().find_map(|&tag| {
                if !data[pos..].starts_with(tag) {
                    return None;
                }
                let b = pos + tag.len() + usize::from(data.get(pos + tag.len()) == Some(&0));
                let s = tag == b"moTriStrip_c";
                let sw = b + 4 * usize::from(data.get(b..b + 4) == Some(SWDL_MAGIC));
                parse_swdl(stream, data, sw, s)
                    .or_else(|| try_geom(stream, data, b, 6, s))
                    .or_else(|| try_geom(stream, data, b, 3, s))
            });
            (mfc, 1)
        };
        if let Some((m, next)) = hit {
            if push_mesh(&mut out, &mut tv, &mut tt, m) {
                pos = next;
                continue;
            }
        }
        pos += step;
    }
    out
}

fn rd<const N: usize>(d: &[u8], p: &mut usize) -> Option<[u8; N]> {
    let b: [u8; N] = d.get(*p..*p + N)?.try_into().ok()?;
    *p += N;
    Some(b)
}
fn rd_u16(d: &[u8], p: &mut usize) -> Option<u16> {
    Some(u16::from_le_bytes(rd(d, p)?))
}
fn rd_u32(d: &[u8], p: &mut usize) -> Option<u32> {
    Some(u32::from_le_bytes(rd(d, p)?))
}
fn rd_f32(d: &[u8], p: &mut usize) -> Option<f32> {
    let v = f32::from_le_bytes(rd(d, p)?);
    v.is_finite().then_some(v)
}
fn rd_vec3(d: &[u8], p: &mut usize) -> Option<[f32; 3]> {
    Some([rd_f32(d, p)?, rd_f32(d, p)?, rd_f32(d, p)?])
}
fn rd_f64(d: &[u8], p: &mut usize) -> Option<f64> {
    let v = f64::from_le_bytes(rd(d, p)?);
    (v.is_finite() && (v as f32).is_finite()).then_some(v)
}

fn parse_swdl(
    stream_name: &str,
    data: &[u8],
    start: usize,
    force_strip: bool,
) -> Option<(ParsedMesh, usize)> {
    let mut pos = start;
    let (version, flags) = (rd_u16(data, &mut pos)?, rd_u16(data, &mut pos)?);
    if version != 1 || (flags & !0x003f) != 0 {
        return None;
    }
    let name_len = usize::from(rd_u16(data, &mut pos)?);
    if name_len > 512 {
        return None;
    }
    let name = std::str::from_utf8(data.get(pos..pos + name_len)?).ok()?;
    pos += name_len;
    if name.chars().any(char::is_control) {
        return None;
    }
    let transform = read_transform(data, &mut pos, flags)?;
    let color = if flags & FLAG_COLOR != 0 {
        let c = rd_vec3(data, &mut pos)?;
        Some(c.iter().all(|v| (0.0..=1.0).contains(v)).then_some(c)?)
    } else {
        None
    };
    let (has_n, is_strip, is_u16) = (
        flags & FLAG_NORMALS != 0,
        force_strip || (flags & FLAG_TRI_STRIP != 0),
        flags & FLAG_INDEX_U16 != 0,
    );
    let v_count = rd_u32(data, &mut pos)? as usize;
    let v_bytes = v_count.checked_mul(if has_n { 24 } else { 12 })?;
    if !(3..=MAX_VERTICES).contains(&v_count) || pos.checked_add(v_bytes)? > data.len() {
        return None;
    }
    let mut vertices = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        let p = rd_vec3(data, &mut pos)?;
        if p.iter().any(|v| v.abs() > 1e6) {
            return None;
        }
        if has_n {
            rd_vec3(data, &mut pos)?;
        }
        vertices.push([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
    }
    let i_count = rd_u32(data, &mut pos)? as usize;
    let (triangles, pos) = read_tris(data, pos, i_count, v_count, is_u16, is_strip)?;
    let mesh = ParsedMesh {
        name: name.into(),
        stream: stream_name.into(),
        transform,
        color,
        vertices,
        triangles,
    };
    Some((mesh, pos))
}

fn read_tris(
    data: &[u8],
    mut pos: usize,
    ic: usize,
    vc: usize,
    u16i: bool,
    strip: bool,
) -> Option<(Vec<[u32; 3]>, usize)> {
    let max_i = if strip {
        MAX_TRIANGLES + 2
    } else {
        MAX_TRIANGLES * 3
    };
    let bytes = ic.checked_mul(if u16i { 2 } else { 4 })?;
    if ic < 3 || (!strip && ic % 3 != 0) || ic > max_i || pos.checked_add(bytes)? > data.len() {
        return None;
    }
    let mut idxs = Vec::with_capacity(ic);
    for _ in 0..ic {
        let i = if u16i {
            u32::from(rd_u16(data, &mut pos)?)
        } else {
            rd_u32(data, &mut pos)?
        };
        if i as usize >= vc {
            return None;
        }
        idxs.push(i);
    }
    let tris: Vec<[u32; 3]> = if !strip {
        idxs.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
    } else {
        (0..idxs.len().saturating_sub(2))
            .filter_map(|i| {
                let (a, b, c) = (idxs[i], idxs[i + 1], idxs[i + 2]);
                let t = if i % 2 == 0 { [a, b, c] } else { [b, a, c] };
                (a != b && b != c && a != c).then_some(t)
            })
            .collect()
    };
    (!tris.is_empty()).then_some((tris, pos))
}

fn read_transform(data: &[u8], pos: &mut usize, flags: u16) -> Option<Mat4> {
    if flags & (FLAG_MAT_F64 | FLAG_MAT_F32) == 0 {
        return Some(IDENTITY);
    }
    let mut m = IDENTITY;
    let use_f64 = flags & FLAG_MAT_F64 != 0;
    for row in &mut m {
        for cell in row {
            *cell = if use_f64 {
                rd_f64(data, pos)?
            } else {
                f64::from(rd_f32(data, pos)?)
            };
        }
    }
    (det3(&m).abs() > 1e-12).then_some(m)
}

fn scan_geometric_blocks(stream_name: &str, data: &[u8]) -> Vec<ParsedMesh> {
    let (mut out, mut total_v, mut total_t, mut off) = (Vec::new(), 0, 0, 0);
    while off + 32 <= data.len() && out.len() < MAX_OBJECTS {
        let cand = try_geom(stream_name, data, off, 6, false)
            .or_else(|| try_geom(stream_name, data, off, 3, false));
        if let Some((m, end)) = cand {
            if push_mesh(&mut out, &mut total_v, &mut total_t, m) {
                off = end.next_multiple_of(4);
                continue;
            }
        }
        off += 4;
    }
    out
}

fn is_mostly_ascii(bytes: &[u8]) -> bool {
    let ascii = bytes
        .iter()
        .filter(|&&b| (0x20..=0x7e).contains(&b) || matches!(b, b'\t' | b'\r' | b'\n'))
        .count();
    bytes.is_empty() || ascii * 10 >= bytes.len() * 9
}

fn try_geom(
    stream: &str,
    data: &[u8],
    off: usize,
    stride: usize,
    strip: bool,
) -> Option<(ParsedMesh, usize)> {
    let mut p0 = off;
    let vc = rd_u32(data, &mut p0)? as usize;
    if !(3..=200_000).contains(&vc) {
        return None;
    }
    let io = p0.checked_add(vc.checked_mul(stride * 4)?)?;
    let ic = u32::from_le_bytes(data.get(io..io + 4)?.try_into().ok()?) as usize;
    let (i_start, end) = (
        io.checked_add(4)?,
        io.checked_add(4)?.checked_add(ic.checked_mul(4)?)?,
    );
    let max_i = if strip { MAX_TRIANGLES + 2 } else { 600_000 };
    if ic < 3
        || (!strip && ic % 3 != 0)
        || ic > max_i
        || end > data.len()
        || is_mostly_ascii(&data[p0..io])
        || is_mostly_ascii(&data[off..end])
    {
        return None;
    }
    let (mut pos, mut min_p, mut max_p, mut ok_n) =
        (p0, [f32::INFINITY; 3], [f32::NEG_INFINITY; 3], 0usize);
    let mut vertices = Vec::with_capacity(vc);
    for _ in 0..vc {
        let p = rd_vec3(data, &mut pos)?;
        if p.iter()
            .any(|&v| v != 0.0 && !(1e-7..=1e4).contains(&v.abs()))
        {
            return None;
        }
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
        }
        if stride == 6 {
            let n = rd_vec3(data, &mut pos)?;
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len.is_finite() && (0.95..=1.05).contains(&len) {
                ok_n += 1;
            }
        }
        vertices.push([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
    }
    let ext = [
        max_p[0] - min_p[0],
        max_p[1] - min_p[1],
        max_p[2] - min_p[2],
    ];
    if ext.iter().filter(|&&e| e.is_finite() && e > 0.0).count() < 2
        || !(1e-5..=1e3).contains(&ext[0].max(ext[1]).max(ext[2]))
        || (stride == 6 && ok_n * 20 < vc * 19)
    {
        return None;
    }
    let (triangles, end) = read_tris(data, i_start, ic, vc, false, strip)?;
    let mut used = vec![false; vc];
    let nz = triangles
        .iter()
        .filter(|&&[a, b, c]| {
            for i in [a, b, c] {
                used[i as usize] = true;
            }
            a != b
                && b != c
                && a != c
                && tri_area2(
                    vertices[a as usize],
                    vertices[b as usize],
                    vertices[c as usize],
                ) > 0.0
        })
        .count();
    if nz * 10 < triangles.len() * 9 || used.into_iter().filter(|&u| u).count() * 2 < vc {
        return None;
    }
    Some((
        ParsedMesh {
            name: String::new(),
            stream: stream.into(),
            transform: IDENTITY,
            color: None,
            vertices,
            triangles,
        },
        end,
    ))
}

fn tri_area2(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cx = ab[1] * ac[2] - ab[2] * ac[1];
    let cy = ab[2] * ac[0] - ab[0] * ac[2];
    let cz = ab[0] * ac[1] - ab[1] * ac[0];
    cx * cx + cy * cy + cz * cz
}
