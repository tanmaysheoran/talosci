use crate::formats::input::{Bytes, Parse, Stop};

use super::super::{Scene, MAX_TRIANGLES, MAX_VERTICES};
use super::ogs_world::{expect, identifier, tag, unsupported, Layouts};

const POSITION: [u32; 3] = [2, 0, 0];
const NORMAL: [u32; 3] = [2, 1, 3];
const TANGENT_FRAME: [[u32; 3]; 2] = [[2, 3, 8], [2, 4, 11]];
const TEX_COORD: [u32; 3] = [1, 2, 6];

pub(super) fn append(
    input: &mut Bytes<'_>,
    world_offset: usize,
    mesh: &[u8],
    layouts: &Layouts<'_>,
    scene: &mut Scene,
) -> Parse<()> {
    tag(input, "OgsSimpleMesh")?;
    let lower = read_point(input)?;
    let upper = read_point(input)?;
    expect(input, &4u32.to_le_bytes())?;
    expect(input, &[1, 0, 1])?;
    tag(input, "VertexFormat")?;
    let format = identifier(input, false)?;
    let stride = read_stride(input, world_offset, layouts, format)?;
    expect(input, &1u32.to_le_bytes())?;
    let vertices = stream_range(input, mesh)?;
    expect(input, &[1])?;
    tag(input, "AIndexBuffer")?;
    identifier(input, false)?;
    expect(input, &[0])?;
    let indices = stream_range(input, mesh)?;

    append_buffers(vertices, indices, stride, lower, upper, scene)
}

pub(super) fn append_packed(
    input: &mut Bytes<'_>,
    mesh: &[u8],
    previous_end: &mut Option<usize>,
    scene: &mut Scene,
) -> Parse<()> {
    expect(input, &[0, 0, 7, 0, 0, 0])?;
    expect(input, &[0; 4])?;
    let offset = input.size(4)?;
    let positions = input.size(4)?;
    let normals = input.size(4)?;
    let uv = input.size(4)?;
    let indices = input.size(4)?;
    let edge_count = input.size(4)?;
    if offset % 4 != 0
        || previous_end.is_some_and(|end| offset != end)
        || positions == 0
        || positions % 3 != 0
        || positions != normals
        || uv != positions / 3 * 2
        || positions / 3 > MAX_VERTICES
        || indices / 3 > MAX_TRIANGLES
        || edge_count > input.remaining() / 4
    {
        return Err(Stop::invalid(
            "invalid packed Fusion OGS mesh buffer lengths",
        ));
    }
    input.skip(edge_count * 4)?;
    let mut bounds = [0.0; 6];
    for axis in &mut bounds {
        *axis = f64::from_bits(input.u64()?);
    }
    let [x0, y0, z0, x1, y1, z1] = bounds;
    let mut stream = Bytes::little(mesh).at(offset);
    let vertices = stream.take(positions / 3 * 32)?;
    let triangles = stream.take(indices * 4)?;
    *previous_end = Some(stream.position());
    append_buffers(vertices, triangles, 32, [x0, y0, z0], [x1, y1, z1], scene)
}

fn append_buffers(
    vertices: &[u8],
    indices: &[u8],
    stride: usize,
    lower: [f64; 3],
    upper: [f64; 3],
    scene: &mut Scene,
) -> Parse<()> {
    if (0..3).any(|axis| {
        !lower[axis].is_finite() || !upper[axis].is_finite() || lower[axis] > upper[axis]
    }) {
        return Err(Stop::invalid("invalid Fusion OGS mesh bounds"));
    }
    if vertices.is_empty()
        || vertices.len() % stride != 0
        || indices.is_empty()
        || indices.len() % 12 != 0
    {
        return Err(Stop::invalid("invalid Fusion OGS mesh buffer lengths"));
    }
    let vertex_count = vertices.len() / stride;
    let base = scene.vertex_count();
    if base + vertex_count > MAX_VERTICES
        || scene.triangle_count() + indices.len() / 12 > MAX_TRIANGLES
    {
        return Err(Stop::limit("Fusion OGS geometry exceeds the scene limit"));
    }
    for vertex in vertices.chunks_exact(stride) {
        let position = read_point(&mut Bytes::little(vertex))?;
        if (0..3).any(|i| {
            let tolerance =
                f64::from(f32::EPSILON) * lower[i].abs().max(upper[i].abs()).max(1.0) * 8.0;
            position[i] < lower[i] - tolerance || position[i] > upper[i] + tolerance
        }) {
            return Err(Stop::invalid(
                "Fusion OGS vertex lies outside its mesh bounds",
            ));
        }
        scene.vertex(position, None).map_err(Stop::invalid)?;
    }
    for triangle in indices.chunks_exact(12) {
        let mut index = Bytes::little(triangle);
        let mut face = [0; 3];
        for vertex in &mut face {
            let local = index.size(4)?;
            if local >= vertex_count {
                return Err(Stop::invalid("out-of-range Fusion OGS triangle index"));
            }
            *vertex = (base + local) as u32;
        }
        scene.triangle(face).map_err(Stop::invalid)?;
    }
    Ok(())
}

fn read_stride(
    input: &mut Bytes<'_>,
    world_offset: usize,
    layouts: &Layouts<'_>,
    key: &[u8],
) -> Parse<usize> {
    let first = *layouts.first.get(key).ok_or_else(unsupported)?;
    let position = world_offset + input.position();
    if first > position {
        return Err(unsupported());
    }
    if first == position {
        return vertex_stride(input);
    }
    vertex_stride(&mut Bytes::little(layouts.world).at(first))
}

fn vertex_stride(input: &mut Bytes<'_>) -> Parse<usize> {
    let attributes = input.u32()?;
    if !matches!(attributes, 3 | 5) {
        return Err(unsupported());
    }
    attribute(input, POSITION)?;
    attribute(input, NORMAL)?;
    if attributes == 5 {
        for entry in TANGENT_FRAME {
            attribute(input, entry)?;
        }
    }
    attribute(input, TEX_COORD)?;
    Ok(if attributes == 5 { 56 } else { 32 })
}

fn attribute(input: &mut Bytes<'_>, entry: [u32; 3]) -> Parse<()> {
    for field in entry {
        expect(input, &field.to_le_bytes())?;
    }
    expect(input, &[0; 12])
}

fn stream_range<'a>(input: &mut Bytes<'_>, mesh: &'a [u8]) -> Parse<&'a [u8]> {
    expect(input, &0u32.to_le_bytes())?;
    let offset = input.size(4)?;
    let length = input.size(4)?;
    Bytes::little(mesh).at(offset).take(length)
}

fn read_point(input: &mut Bytes<'_>) -> Parse<[f64; 3]> {
    let mut point = [0.0; 3];
    for axis in &mut point {
        let value = f32::from_bits(input.u32()?);
        if !value.is_finite() {
            return Err(Stop::invalid("non-finite Fusion OGS mesh coordinate"));
        }
        *axis = f64::from(value);
    }
    Ok(point)
}
