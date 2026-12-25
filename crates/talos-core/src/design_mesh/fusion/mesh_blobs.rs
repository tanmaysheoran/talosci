use super::super::geom::triangulate_ring;
use super::super::{Result, MAX_TRIANGLES, MAX_VERTICES};

pub(super) struct RawMesh {
    pub(super) positions: Vec<[f64; 3]>,
    pub(super) triangles: Vec<[u32; 3]>,
}

fn check_point(p: [f64; 3]) -> Result<[f64; 3]> {
    if p.iter().any(|&v| !v.is_finite() || !(v as f32).is_finite()) {
        return Err("non-finite mesh coordinate".into());
    }
    Ok(p)
}

pub(super) fn parse_stl(bytes: &[u8]) -> Result<RawMesh> {
    if is_binary_stl(bytes) {
        parse_binary_stl(bytes)
    } else {
        parse_ascii_stl(bytes)
    }
}

fn is_binary_stl(bytes: &[u8]) -> bool {
    if bytes.len() < 84 {
        return false;
    }
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    count
        .checked_mul(50)
        .and_then(|n| n.checked_add(84))
        .is_some_and(|total| total == bytes.len())
}

fn parse_binary_stl(bytes: &[u8]) -> Result<RawMesh> {
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    if count > MAX_TRIANGLES || count.saturating_mul(3) > MAX_VERTICES {
        return Err("STL triangle limit exceeded".into());
    }
    let mut positions = Vec::with_capacity(count * 3);
    let mut triangles = Vec::with_capacity(count);
    let mut offset = 84usize;
    for _ in 0..count {
        offset += 12;
        let base = positions.len() as u32;
        for _ in 0..3 {
            let x = f64::from(f32_le(&bytes[offset..offset + 4]));
            let y = f64::from(f32_le(&bytes[offset + 4..offset + 8]));
            let z = f64::from(f32_le(&bytes[offset + 8..offset + 12]));
            offset += 12;
            positions.push(check_point([x, y, z])?);
        }
        triangles.push([base, base + 1, base + 2]);
        offset += 2;
    }
    Ok(RawMesh {
        positions,
        triangles,
    })
}

fn f32_le(slice: &[u8]) -> f32 {
    f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

fn parse_ascii_stl(bytes: &[u8]) -> Result<RawMesh> {
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8 in ASCII STL")?;
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    let mut loop_verts: Vec<u32> = Vec::with_capacity(3);
    for line in text.lines() {
        let trimmed = line.trim();
        let mut parts = trimmed.split_whitespace();
        let Some(head) = parts.next() else {
            continue;
        };
        if head.eq_ignore_ascii_case("vertex") {
            let p = parse_xyz(&mut parts, "STL vertex")?;
            if positions.len() >= MAX_VERTICES {
                return Err("STL vertex limit exceeded".into());
            }
            loop_verts.push(positions.len() as u32);
            positions.push(p);
        } else if head.eq_ignore_ascii_case("endloop") {
            if loop_verts.len() >= 3 {
                for i in 1..loop_verts.len() - 1 {
                    if triangles.len() >= MAX_TRIANGLES {
                        return Err("STL triangle limit exceeded".into());
                    }
                    triangles.push([loop_verts[0], loop_verts[i], loop_verts[i + 1]]);
                }
            }
            loop_verts.clear();
        }
    }
    Ok(RawMesh {
        positions,
        triangles,
    })
}

pub(super) fn parse_obj(bytes: &[u8]) -> Result<RawMesh> {
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8 in OBJ mesh")?;
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(head) = parts.next() else {
            continue;
        };
        match head {
            "v" => {
                if positions.len() >= MAX_VERTICES {
                    return Err("OBJ vertex limit exceeded".into());
                }
                positions.push(parse_xyz(&mut parts, "OBJ vertex")?);
            }
            "f" => {
                let mut ring_idx = Vec::new();
                for token in parts {
                    let idx_str = token.split('/').next().unwrap_or("");
                    let raw: isize = idx_str.parse().map_err(|_| "invalid OBJ face index")?;
                    let idx = resolve_obj_index(raw, positions.len())?;
                    ring_idx.push(idx);
                }
                append_ring_tris(&positions, &ring_idx, &mut triangles)?;
            }
            _ => {}
        }
    }
    Ok(RawMesh {
        positions,
        triangles,
    })
}

fn resolve_obj_index(raw: isize, vertex_count: usize) -> Result<usize> {
    let idx = if raw > 0 {
        (raw - 1) as usize
    } else if raw < 0 {
        let rel = vertex_count as isize + raw;
        if rel < 0 {
            return Err("OBJ negative face index out of range".into());
        }
        rel as usize
    } else {
        return Err("OBJ zero face index is invalid".into());
    };
    if idx >= vertex_count {
        return Err("OBJ face index out of range".into());
    }
    Ok(idx)
}

pub(super) fn parse_tsm(bytes: &[u8]) -> Result<RawMesh> {
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8 in T-Spline .tsm")?;
    if !text.contains('<') {
        return parse_obj(bytes);
    }
    let mut positions = Vec::new();
    let mut face_rings: Vec<Vec<usize>> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('>') else {
            break;
        };
        let tag = after_open[..close].trim();
        rest = &after_open[close + 1..];
        if tag.starts_with('!') || tag.starts_with('?') || tag.starts_with('/') {
            continue;
        }
        let self_closing = tag.ends_with('/');
        let inner = tag.trim_end_matches('/').trim();
        let name_end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let attrs = &inner[name_end..];
        if matches!(
            name.as_str(),
            "v" | "vertex" | "point" | "controlpoint" | "p"
        ) {
            if let Some(pt) = parse_attr_xyz(attrs)? {
                push_vertex(&mut positions, pt)?;
            } else if !self_closing {
                if let Some(body) = take_element_body(rest, &name) {
                    let mut nums = split_numbers(body);
                    if let Ok(pt) = parse_xyz(&mut nums, "TSM vertex") {
                        push_vertex(&mut positions, pt)?;
                    }
                }
            }
        } else if matches!(name.as_str(), "f" | "face" | "polygon") {
            let text_idx = attr_value(attrs, "vertices")
                .or_else(|| attr_value(attrs, "v"))
                .or_else(|| attr_value(attrs, "indices"));
            let body = if let Some(val) = text_idx {
                Some(val)
            } else if !self_closing {
                take_element_body(rest, &name)
            } else {
                None
            };
            if let Some(body) = body {
                let mut ring = Vec::new();
                for token in split_numbers(body) {
                    let idx: usize = token.parse().map_err(|_| "invalid TSM face index")?;
                    ring.push(idx);
                }
                if ring.len() >= 3 {
                    face_rings.push(ring);
                }
            }
        }
    }
    let mut triangles = Vec::new();
    for ring in face_rings {
        for &idx in &ring {
            if idx >= positions.len() {
                return Err("TSM face vertex index out of range".into());
            }
        }
        append_ring_tris(&positions, &ring, &mut triangles)?;
    }
    Ok(RawMesh {
        positions,
        triangles,
    })
}

fn push_vertex(positions: &mut Vec<[f64; 3]>, p: [f64; 3]) -> Result<()> {
    if positions.len() >= MAX_VERTICES {
        return Err("TSM vertex limit exceeded".into());
    }
    positions.push(check_point(p)?);
    Ok(())
}

fn parse_attr_xyz(attrs: &str) -> Result<Option<[f64; 3]>> {
    let (Some(xs), Some(ys), Some(zs)) = (
        attr_value(attrs, "x"),
        attr_value(attrs, "y"),
        attr_value(attrs, "z"),
    ) else {
        return Ok(None);
    };
    let x: f64 = xs.parse().map_err(|_| "invalid TSM x coordinate")?;
    let y: f64 = ys.parse().map_err(|_| "invalid TSM y coordinate")?;
    let z: f64 = zs.parse().map_err(|_| "invalid TSM z coordinate")?;
    Ok(Some(check_point([x, y, z])?))
}

fn attr_value<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut pos = 0usize;
    while pos < attrs.len() {
        let rest = attrs[pos..].trim_start();
        pos = attrs.len() - rest.len();
        let eq = rest.find('=')?;
        let name = rest[..eq].trim();
        let after_eq = rest[eq + 1..].trim_start();
        let quote = after_eq.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let val_start = 1;
        let val_end = after_eq[val_start..].find(quote)?;
        let value = &after_eq[val_start..val_start + val_end];
        if name.eq_ignore_ascii_case(key) {
            return Some(value);
        }
        let consumed = (attrs.len() - after_eq.len()) - pos + val_start + val_end + 1;
        pos += consumed;
    }
    None
}

fn take_element_body<'a>(rest: &'a str, name: &str) -> Option<&'a str> {
    let end_tag = format!("</{name}");
    let lower = rest.to_ascii_lowercase();
    let end = lower.find(&end_tag)?;
    Some(rest[..end].trim())
}

fn split_numbers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
}

fn parse_xyz<'a>(parts: &mut impl Iterator<Item = &'a str>, label: &str) -> Result<[f64; 3]> {
    let x: f64 = parts
        .next()
        .ok_or_else(|| format!("missing x in {label}"))?
        .parse()
        .map_err(|_| format!("invalid x in {label}"))?;
    let y: f64 = parts
        .next()
        .ok_or_else(|| format!("missing y in {label}"))?
        .parse()
        .map_err(|_| format!("invalid y in {label}"))?;
    let z: f64 = parts
        .next()
        .ok_or_else(|| format!("missing z in {label}"))?
        .parse()
        .map_err(|_| format!("invalid z in {label}"))?;
    check_point([x, y, z])
}

fn append_ring_tris(
    positions: &[[f64; 3]],
    ring_idx: &[usize],
    triangles: &mut Vec<[u32; 3]>,
) -> Result<()> {
    if ring_idx.len() < 3 {
        return Ok(());
    }
    let pts: Vec<[f64; 3]> = ring_idx.iter().map(|&i| positions[i]).collect();
    let local_tris = match triangulate_ring(&pts) {
        Ok(tris) => tris,
        Err(_) => return Ok(()),
    };
    for [a, b, c] in local_tris {
        if triangles.len() >= MAX_TRIANGLES {
            return Err("mesh triangle limit exceeded".into());
        }
        triangles.push([ring_idx[a] as u32, ring_idx[b] as u32, ring_idx[c] as u32]);
    }
    Ok(())
}
