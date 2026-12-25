use super::super::super::{Result, MAX_TRIANGLES, MAX_VERTICES};
use super::super::MeshData;
use super::MAX_FACE_EDGES;

const INDEX_MASK: u32 = 0x1fff_ffff;

pub(super) fn decode(bytes: &[u8], allow_cached_input: bool) -> Result<Option<MeshData>> {
    let Some(nul) = bytes.iter().position(|&byte| byte == 0) else {
        return Ok(None);
    };
    let attr = &bytes[..nul];
    if (attr != b"o" && !(allow_cached_input && attr == b"ci")) || bytes.get(nul + 1) != Some(&0x20)
    {
        return Ok(None);
    }
    let mut at = nul + 2;
    let vertex_values = take_array(bytes, &mut at, MAX_VERTICES * 3)?;
    if vertex_values.is_empty() || vertex_values.len() % 3 != 0 {
        return Err("invalid Maya serialized mesh vertex count".into());
    }
    let positions: Vec<[f64; 3]> = vertex_values
        .chunks_exact(3)
        .map(|xyz| {
            [
                f64::from(f32::from_bits(xyz[0])),
                f64::from(f32::from_bits(xyz[1])),
                f64::from(f32::from_bits(xyz[2])),
            ]
        })
        .collect();
    if positions.iter().flatten().any(|value| !value.is_finite()) {
        return Err("non-finite Maya serialized mesh position".into());
    }

    let endpoint_values = take_array(bytes, &mut at, MAX_TRIANGLES * 6)?;
    if endpoint_values.is_empty() || endpoint_values.len() % 2 != 0 {
        return Err("invalid Maya serialized mesh edge count".into());
    }
    let mut edges = Vec::with_capacity(endpoint_values.len() / 2);
    for endpoints in endpoint_values.chunks_exact(2) {
        let edge = [
            (endpoints[0] & INDEX_MASK) as usize,
            (endpoints[1] & INDEX_MASK) as usize,
        ];
        if edge[0] == edge[1] || edge.iter().any(|&index| index >= positions.len()) {
            return Err("invalid vertex reference in Maya serialized mesh edge".into());
        }
        edges.push(edge);
    }

    let face_edges = take_array(bytes, &mut at, MAX_TRIANGLES * 3)?;
    if face_edges.is_empty() {
        return Err("Maya serialized mesh has no face edges".into());
    }
    let references: Vec<usize> = face_edges.into_iter().map(|index| index as usize).collect();
    if references
        .iter()
        .any(|&reference| ((reference as u32) & INDEX_MASK) as usize >= edges.len())
    {
        return Err("invalid edge reference in Maya serialized mesh face".into());
    }
    let faces = decode_face_loops(&edges, &references)?;
    Ok(Some(MeshData {
        positions,
        faces,
        generator: None,
    }))
}

fn take_array(bytes: &[u8], at: &mut usize, limit: usize) -> Result<Vec<u32>> {
    let count_end = at.checked_add(4).ok_or("Maya mesh offset overflow")?;
    let count_bytes = bytes
        .get(*at..count_end)
        .ok_or("truncated Maya mesh array count")?;
    let count = usize::try_from(u32::from_be_bytes(count_bytes.try_into().unwrap()))
        .map_err(|_| "Maya mesh array count exceeds platform size")?;
    if count > limit {
        return Err("Maya serialized mesh array exceeds budget".into());
    }
    let size = count
        .checked_mul(4)
        .ok_or("Maya mesh array size overflow")?;
    let end = count_end
        .checked_add(size)
        .ok_or("Maya mesh array size overflow")?;
    let data = bytes
        .get(count_end..end)
        .ok_or("truncated Maya mesh array")?;
    *at = end;
    Ok(data
        .chunks_exact(4)
        .map(|word| u32::from_be_bytes(word.try_into().unwrap()))
        .collect())
}

fn decode_face_loops(edges: &[[usize; 2]], refs: &[usize]) -> Result<Vec<Vec<usize>>> {
    let mut faces = Vec::new();
    let mut face = Vec::new();
    let mut start = None;
    let mut current = None;
    let mut loops = 0usize;
    for &reference in refs {
        let raw = reference as u32;
        let edge_id = (raw & INDEX_MASK) as usize;
        let [a, b] = *edges
            .get(edge_id)
            .ok_or("invalid edge reference in Maya serialized mesh face")?;
        let (from, to) = if raw & 0x8000_0000 == 0 {
            (a, b)
        } else {
            (b, a)
        };
        if let Some(expected) = current {
            if from != expected {
                return Err("disconnected Maya serialized mesh face loop".into());
            }
        } else {
            start = Some(from);
            face.push(from);
        }
        let loop_end = raw & 0x4000_0000 != 0;
        let face_end = raw & 0x2000_0000 != 0;
        if face_end && !loop_end {
            return Err("invalid Maya serialized mesh face-end flag".into());
        }
        if Some(to) == start {
            if !loop_end {
                return Err("Maya serialized mesh loop closes without an end flag".into());
            }
            if face.len() < 3 {
                return Err("Maya serialized mesh face has fewer than three edges".into());
            }
            loops += 1;
            if face_end {
                if loops > 1 {
                    return Err(super::OMITTED_HOLES_ERROR.into());
                }
                faces.push(std::mem::take(&mut face));
                loops = 0;
            } else {
                if loops > 1 {
                    return Err(super::OMITTED_HOLES_ERROR.into());
                }
                face.clear();
            }
            start = None;
            current = None;
            if faces.len() > MAX_TRIANGLES {
                return Err("Maya serialized mesh exceeds triangle budget".into());
            }
        } else {
            if loop_end {
                return Err("Maya serialized mesh loop ends before closing".into());
            }
            if face.contains(&to) || face.len() >= MAX_FACE_EDGES {
                return Err("invalid or oversized Maya serialized mesh face loop".into());
            }
            face.push(to);
            current = Some(to);
        }
    }
    if !face.is_empty() || loops != 0 {
        return Err("open Maya serialized mesh face loop".into());
    }
    Ok(faces)
}

#[cfg(test)]
mod tests {
    use super::decode;

    fn mesh_blob(attr: &[u8], points: &[[f32; 3]], edges: &[[u32; 2]], refs: &[u32]) -> Vec<u8> {
        let mut bytes = attr.to_vec();
        bytes.extend_from_slice(&[0, 0x20]);
        push_array(
            &mut bytes,
            points.iter().flatten().map(|value| value.to_bits()),
        );
        push_array(&mut bytes, edges.iter().flatten().copied());
        push_array(&mut bytes, refs.iter().copied());
        bytes
    }

    fn push_array(bytes: &mut Vec<u8>, values: impl Iterator<Item = u32>) {
        let values: Vec<_> = values.collect();
        bytes.extend_from_slice(&(values.len() as u32).to_be_bytes());
        for value in values {
            bytes.extend_from_slice(&value.to_be_bytes());
        }
    }

    #[test]
    fn cached_input_requires_an_explicit_safety_decision() {
        let blob = mesh_blob(
            b"ci",
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1], [1, 2], [2, 0]],
            &[0, 1, 0x6000_0002],
        );
        assert!(decode(&blob, false).unwrap().is_none());
        assert_eq!(decode(&blob, true).unwrap().unwrap().faces, [vec![0, 1, 2]]);
    }

    #[test]
    fn edge_orientation_flags_control_the_decoded_face_winding() {
        let blob = mesh_blob(
            b"o",
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[1, 0], [2, 1], [0, 2]],
            &[0x8000_0000, 0x8000_0001, 0xe000_0002],
        );
        assert_eq!(
            decode(&blob, false).unwrap().unwrap().faces,
            [vec![0, 1, 2]]
        );
    }

    #[test]
    fn serialized_face_hole_loops_are_explicitly_unsupported() {
        let blob = mesh_blob(
            b"o",
            &[
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 4.0, 0.0],
                [0.0, 4.0, 0.0],
                [1.0, 1.0, 0.0],
                [2.0, 1.0, 0.0],
                [2.0, 2.0, 0.0],
                [1.0, 2.0, 0.0],
            ],
            &[
                [0, 1],
                [1, 2],
                [2, 3],
                [3, 0],
                [4, 5],
                [5, 6],
                [6, 7],
                [7, 4],
            ],
            &[0, 1, 2, 0x4000_0003, 4, 5, 6, 0x6000_0007],
        );
        assert_eq!(
            decode(&blob, false).err().unwrap().to_string(),
            "Maya polygons with holes were omitted"
        );
    }
}
