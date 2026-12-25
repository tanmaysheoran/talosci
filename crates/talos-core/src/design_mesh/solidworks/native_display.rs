use crate::formats::input::{find, Bytes};

use super::super::geom::IDENTITY;
use super::super::{MAX_OBJECTS, MAX_TRIANGLES, MAX_VERTICES};
use super::display_lists::ParsedMesh;

pub(super) const HEADER: &[u8] = b"\x01\0\0\0\x01\0\0\0";
pub(super) const DRAWING_HEADER: &[u8] = b"\x01\0\0\0\0\0\0\0";
pub(super) const BODY: &[u8] = b"\xff\xff\x01\0\x14\0uoTempBodyTessData_c";
const FACE: &[u8] = b"\xff\xff\x01\0\x14\0uoTempFaceTessData_c";
const INTS: [u32; 3] = [4, 8, 2];
const VECTORS: [u32; 3] = [12, 100, 2];
const STRIP_HEADER: &[u8] = b"\x04\0\0\0\x08\0\0\0\x02\0\0\0";

#[derive(Default)]
pub(super) struct Classes {
    face_ref: Option<u16>,
}

#[derive(Default)]
pub(super) struct Surface {
    pub(super) vertices: Vec<[f64; 3]>,
    pub(super) triangles: Vec<[u32; 3]>,
}

impl Surface {
    pub(super) fn into_mesh(self, stream: &str) -> ParsedMesh {
        ParsedMesh {
            name: String::new(),
            stream: stream.into(),
            transform: IDENTITY,
            color: None,
            vertices: self.vertices,
            triangles: self.triangles,
        }
    }
}

pub(super) fn parse_part(stream: &str, data: &[u8]) -> Option<Vec<ParsedMesh>> {
    let body = find(data, BODY)?;
    let count = u16_at(data, body.checked_sub(2)?)? as usize;
    let mut classes = Classes::default();
    classes
        .bodies(data, body, count)
        .map(|bodies| bodies.into_iter().map(|s| s.into_mesh(stream)).collect())
}

impl Classes {
    pub(super) fn bodies(
        &mut self,
        data: &[u8],
        mut pos: usize,
        count: usize,
    ) -> Option<Vec<Surface>> {
        if !(1..=MAX_OBJECTS).contains(&count) {
            return None;
        }
        let (mut vertices, mut triangles) = (0, 0);
        let mut bodies = Vec::new();
        for body in 0..count {
            let mut input = Bytes::little(data).at(pos);
            if input.clone().take(BODY.len()).ok() == Some(BODY) {
                input.skip(BODY.len()).ok()?;
            } else if input.u16().ok()? != self.face_ref?.checked_sub(2)? {
                return None;
            }
            let faces = usize::from(input.u16().ok()?);
            if faces == 0 || faces > MAX_TRIANGLES - triangles {
                return None;
            }
            pos = input.position();
            let mut surface = Surface::default();
            for face in 0..faces {
                if body == 0 && face == 0 && data.get(pos..)?.starts_with(FACE) {
                    pos += FACE.len();
                } else if face == 0 {
                    if u16_at(data, pos)? != self.face_ref? {
                        return None;
                    }
                    pos += 2;
                } else {
                    let (next, class, starts_body) = next_face(data, pos, self.face_ref)?;
                    if starts_body {
                        return None;
                    }
                    self.face_ref = Some(class);
                    pos = next;
                }
                let (end, v, t) = read_face(
                    data,
                    pos,
                    &mut surface,
                    MAX_VERTICES - vertices,
                    MAX_TRIANGLES - triangles,
                )?;
                pos = end;
                vertices += v;
                triangles += t;
            }
            if surface.triangles.is_empty() {
                return None;
            }
            bodies.push(surface);
            if body + 1 < count {
                let (next, class, starts_body) = next_face(data, pos, self.face_ref)?;
                if !starts_body {
                    return None;
                }
                self.face_ref = Some(class);
                pos = next - 6;
            }
        }
        if let Some(class) = self.face_ref {
            if next_face(data, pos, Some(class)).is_some() {
                return None;
            }
        }
        Some(bodies)
    }
}

fn u16_at(data: &[u8], pos: usize) -> Option<u16> {
    Bytes::little(data).at(pos).u16().ok()
}

fn next_face(data: &[u8], mut pos: usize, expected: Option<u16>) -> Option<(usize, u16, bool)> {
    let after_previous = pos;
    while let Some(hit) = find(data.get(pos..)?, STRIP_HEADER) {
        let start = pos + hit;
        pos = start + STRIP_HEADER.len();
        let Some(face) = start
            .checked_sub(8)
            .filter(|&start| start >= after_previous + 2)
        else {
            continue;
        };
        let class = u16_at(data, face - 2)?;
        if (0x8001..=0xfffe).contains(&class)
            && expected.is_none_or(|known| known == class)
            && face_structure(data, face).is_some()
        {
            let starts_body = face >= after_previous + 6
                && u16_at(data, face - 6) == class.checked_sub(2)
                && u16_at(data, face - 4)? != 0;
            return Some((face, class, starts_body));
        }
    }
    None
}

fn array<'a>(input: &mut Bytes<'a>, header: [u32; 3]) -> Option<&'a [u8]> {
    for field in header {
        if input.u32().ok()? != field {
            return None;
        }
    }
    let count = input.size(4).ok()?;
    input.take(count.checked_mul(header[0] as usize)?).ok()
}

fn ints(raw: &[u8]) -> impl Iterator<Item = usize> + '_ {
    raw.chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
}

fn vectors(raw: &[u8]) -> impl Iterator<Item = [f64; 3]> + '_ {
    raw.chunks_exact(12).map(|v| {
        std::array::from_fn(|i| {
            f64::from(f32::from_le_bytes(v[i * 4..i * 4 + 4].try_into().unwrap()))
        })
    })
}

struct Face<'a> {
    facets: usize,
    strips: &'a [u8],
    points: &'a [u8],
    normals: &'a [u8],
    edge_counts: &'a [u8],
    edge_bytes: usize,
    end: usize,
}

fn face_structure(data: &[u8], pos: usize) -> Option<Face<'_>> {
    let mut input = Bytes::little(data).at(pos);
    let facets = input.size(4).ok()?;
    let strips_count = input.size(4).ok()?;
    let strips = array(&mut input, INTS)?;
    if strips.is_empty() || strips.len() / 4 != strips_count {
        return None;
    }
    let points = array(&mut input, VECTORS)?;
    let normals = array(&mut input, VECTORS)?;
    let edges = array(&mut input, INTS)?;
    let edge_counts = array(&mut input, INTS)?;
    let flags = array(&mut input, [1, 8, 2])?;
    if points.len() != normals.len()
        || points.len() / 12 > MAX_VERTICES
        || edge_counts.len() != strips.len()
        || edges.len() / 4 != flags.len()
    {
        return None;
    }
    Some(Face {
        facets,
        strips,
        points,
        normals,
        edge_counts,
        edge_bytes: flags.len(),
        end: input.position(),
    })
}

fn read_face(
    data: &[u8],
    pos: usize,
    surface: &mut Surface,
    vertex_limit: usize,
    triangle_limit: usize,
) -> Option<(usize, usize, usize)> {
    let face = face_structure(data, pos)?;
    let (mut vertex_count, mut triangle_count, mut edge_bytes) = (0usize, 0usize, 0usize);
    for (length, edges) in ints(face.strips).zip(ints(face.edge_counts)) {
        if length < 3 || length > vertex_limit || edges != 2 * (length - 1) {
            return None;
        }
        vertex_count = vertex_count.checked_add(length)?;
        triangle_count = triangle_count.checked_add(length - 2)?;
        edge_bytes = edge_bytes.checked_add(edges)?;
    }
    if vertex_count != face.points.len() / 12
        || vertex_count > vertex_limit
        || triangle_count != face.facets
        || triangle_count > triangle_limit
        || edge_bytes != face.edge_bytes
    {
        return None;
    }
    let base = surface.vertices.len();
    for (point, normal) in vectors(face.points).zip(vectors(face.normals)) {
        let norm_sq = normal.iter().map(|n| n * n).sum::<f64>();
        if !point.iter().all(|p| p.is_finite() && p.abs() <= 1e6) || !(0.9..=1.1).contains(&norm_sq)
        {
            return None;
        }
        surface.vertices.push(point);
    }
    let mut offset = 0;
    for length in ints(face.strips) {
        for i in 0..length - 2 {
            let mut indices = [
                base + offset + i,
                base + offset + i + 1,
                base + offset + i + 2,
            ];
            if i % 2 != 0 {
                indices.swap(0, 1);
            }
            let [a, b, c] = indices.map(|idx| surface.vertices[idx]);
            let ab: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
            let ac: [f64; 3] = std::array::from_fn(|k| c[k] - a[k]);
            let cross: [f64; 3] = std::array::from_fn(|k| {
                ab[(k + 1) % 3] * ac[(k + 2) % 3] - ab[(k + 2) % 3] * ac[(k + 1) % 3]
            });
            if cross == [0.0; 3] {
                continue;
            }
            let agrees = indices.iter().any(|&idx| {
                let start = 12 * (idx - base);
                let normal = vectors(&face.normals[start..start + 12]).next().unwrap();
                cross.iter().zip(normal).map(|(a, b)| a * b).sum::<f64>() > 0.0
            });
            if !agrees {
                return None;
            }
            surface.triangles.push(indices.map(|idx| idx as u32));
        }
        offset += length;
    }
    Some((face.end, vertex_count, triangle_count))
}
