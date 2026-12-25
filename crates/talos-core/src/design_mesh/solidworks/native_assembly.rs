use std::collections::{HashMap, HashSet};

use crate::formats::input::{find, Bytes};

use super::super::geom::{det3, Mat4, IDENTITY};
use super::super::{MAX_OBJECTS, MAX_TRIANGLES, MAX_VERTICES};
use super::display_lists::ParsedMesh;
use super::native_display::{Classes, Surface, BODY};

pub(super) const ASSEMBLY: &[u8] = b"\xff\xff\x01\0\x17\0uoTempAssemblySHDData_c";
const PART: &[u8] = b"\xff\xff\x01\0\x14\0uoTempPartTessData_c";
const STRING: &[u8] = b"\xff\xfe\xff";

#[derive(PartialEq, Eq, Hash)]
struct PartKey {
    path: String,
    config: String,
    revision: [u8; 12],
}

struct Occurrence {
    name: String,
    key: PartKey,
    transform: Mat4,
    part_slot: usize,
}

fn string(input: &mut Bytes<'_>) -> Option<String> {
    if input.take(3).ok()? != STRING {
        return None;
    }
    let count = usize::from(input.u8().ok()?);
    if count == 255 {
        return None;
    }
    let units: Vec<_> = input
        .take(count * 2)
        .ok()?
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    let text = String::from_utf16(&units).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

fn double(input: &mut Bytes<'_>) -> Option<f64> {
    let n = f64::from_bits(input.u64().ok()?);
    (n.is_finite() && n.abs() <= 1e6).then_some(n)
}

fn transform(input: &mut Bytes<'_>) -> Option<Mat4> {
    let mut m = IDENTITY;
    match input.u8().ok()? {
        0 => {}
        1 => {
            for col in 0..3 {
                for row in &mut m[..3] {
                    row[col] = double(input)?;
                }
            }
        }
        _ => return None,
    }
    for (axis, row) in m[..3].iter().enumerate() {
        for (other_axis, other) in m[..3].iter().enumerate() {
            let dot = row[..3].iter().zip(other).map(|(a, b)| a * b).sum::<f64>();
            let expected = f64::from(axis == other_axis);
            if (dot - expected).abs() > 1e-6 {
                return None;
            }
        }
    }
    for row in &mut m[..3] {
        row[3] = double(input)?;
    }
    let scale = double(input)?;
    if scale.abs() < 1e-6 {
        return None;
    }
    for row in &mut m[..3] {
        for axis in &mut row[..3] {
            *axis *= scale;
        }
    }
    (input.u8().ok()? == 0 && det3(&m).abs() >= 1e-18).then_some(m)
}

fn occurrence(data: &[u8], off: usize) -> Option<Occurrence> {
    let mut input = Bytes::little(data).at(off);
    let name = string(&mut input)?;
    let transform = transform(&mut input)?;
    for _ in 0..9 {
        double(&mut input)?;
    }
    input.skip(10).ok()?;
    let config = string(&mut input)?;
    let revision = input.take(12).ok()?.try_into().ok()?;
    let _model_name = string(&mut input)?;
    let path = string(&mut input)?;
    let slot = input.position();
    if path.is_empty() {
        return Some(Occurrence {
            name,
            key: PartKey {
                path,
                config,
                revision,
            },
            transform,
            part_slot: slot,
        });
    }
    if !path.to_ascii_lowercase().ends_with(".sldprt") || config.is_empty() {
        return None;
    }
    input.skip(44).ok()?;
    if input.clone().u32().ok()? == u32::MAX {
        input.u32().ok()?;
        if input.u32().ok()? != 0 {
            return None;
        }
    } else {
        input.skip(8).ok()?;
        if input.u32().ok()? != u32::MAX || input.u32().ok()? != 0 {
            return None;
        }
        string(&mut input)?;
        string(&mut input)?;
        string(&mut input)?;
        input.skip(12).ok()?;
    }
    Some(Occurrence {
        name,
        key: PartKey {
            path,
            config,
            revision,
        },
        transform,
        part_slot: input.position(),
    })
}

fn child_name(name: &str, root: &str) -> bool {
    let Some((component, parent)) = name.rsplit_once('@') else {
        return false;
    };
    parent == root
        && component.rsplit_once('-').is_some_and(|(part, number)| {
            !part.is_empty() && !part.contains('@') && number.parse::<u32>().is_ok_and(|n| n > 0)
        })
}

fn occurrences(data: &[u8], marker: usize, count: usize) -> Option<Vec<(usize, Occurrence)>> {
    let first_at = marker + ASSEMBLY.len();
    let first = occurrence(data, first_at)?;
    let root = first
        .name
        .rsplit_once('@')
        .map_or(first.name.as_str(), |(_, root)| root)
        .to_owned();
    if !first.key.path.is_empty() && !child_name(&first.name, &root) {
        return None;
    }
    let mut off = first.part_slot;
    let mut found = vec![(marker, first)];
    let mut class = None;
    while let Some(delta) = find(data.get(off..)?, STRING) {
        let start = off + delta;
        off = start + STRING.len();
        let Some(tag_at) = start.checked_sub(2) else {
            continue;
        };
        let tag = Bytes::little(data).at(tag_at).u16().ok()?;
        if !(0x8001..=0xfffe).contains(&tag) || class.is_some_and(|expected| expected != tag) {
            continue;
        }
        let mut input = Bytes::little(data).at(start);
        if !string(&mut input).is_some_and(|name| child_name(&name, &root)) {
            continue;
        }
        let occ = occurrence(data, start)?;
        off = occ.part_slot;
        class = Some(tag);
        found.push((tag_at, occ));
        if found.len() > count {
            return None;
        }
    }
    (found.len() == count).then_some(found)
}

pub(super) fn parse(stream: &str, data: &[u8], marker: usize) -> Option<Vec<ParsedMesh>> {
    let count = Bytes::little(data).at(marker.checked_sub(2)?).u16().ok()? as usize;
    if !(1..=MAX_OBJECTS).contains(&count) {
        return None;
    }
    let entries = occurrences(data, marker, count)?;
    let mut output = Vec::new();
    let mut names = HashSet::new();
    let mut sources = HashMap::<&PartKey, (Vec<Surface>, Option<u16>)>::new();
    let mut refs = HashMap::<u16, &PartKey>::new();
    let mut classes = Classes::default();
    let mut part_class = None;
    let (mut vertices, mut triangles) = (0, 0);
    for (index, (_, occ)) in entries.iter().enumerate() {
        let end = entries.get(index + 1).map_or(data.len(), |(p, _)| *p);
        let bytes = data.get(occ.part_slot..end)?;
        if !names.insert(&occ.name) {
            return None;
        }
        if occ.key.path.is_empty() {
            let decl = find(bytes, PART)?;
            let count = Bytes::little(bytes).at(decl + PART.len()).u16().ok()?;
            if index != 0 || count != 0 || find(bytes, BODY).is_some() {
                return None;
            }
            continue;
        }
        let mut input = Bytes::little(bytes);
        let mut reused = false;
        let body_count = if bytes.starts_with(PART) {
            input.skip(PART.len()).ok()?;
            input.u16().ok()?
        } else {
            let tag = input.u16().ok()?;
            if tag == 0 {
                continue;
            }
            if (0x8001..=0xfffe).contains(&tag) {
                if part_class.is_some_and(|expected| tag != expected) {
                    return None;
                }
                part_class = Some(tag);
                input.u16().ok()?
            } else if tag < 0x8000 {
                let (surfaces, known_ref) = sources.get_mut(&occ.key)?;
                if surfaces.is_empty()
                    || known_ref.is_some_and(|r| r != tag)
                    || refs.insert(tag, &occ.key).is_some_and(|k| k != &occ.key)
                {
                    return None;
                }
                *known_ref = Some(tag);
                reused = true;
                0
            } else {
                return None;
            }
        };
        if body_count != 0 {
            let surfaces = classes.bodies(bytes, input.position(), usize::from(body_count))?;
            if sources.insert(&occ.key, (surfaces, None)).is_some() {
                return None;
            }
        }
        if reused || body_count != 0 {
            let (surfaces, _) = sources.get(&occ.key)?;
            for (body_index, surface) in surfaces.iter().enumerate() {
                vertices += surface.vertices.len();
                triangles += surface.triangles.len();
                if output.len() >= MAX_OBJECTS
                    || vertices > MAX_VERTICES
                    || triangles > MAX_TRIANGLES
                {
                    return None;
                }
                output.push(ParsedMesh {
                    name: if surfaces.len() == 1 {
                        occ.name.clone()
                    } else {
                        format!("{} / body {}", occ.name, body_index + 1)
                    },
                    stream: stream.into(),
                    transform: occ.transform,
                    color: None,
                    vertices: surface.vertices.clone(),
                    triangles: surface.triangles.clone(),
                });
            }
        }
    }
    Some(output)
}
