use std::collections::BTreeMap;

use crate::formats::input::{find, Bytes, Parse, Stop};

use super::super::{Scene, MAX_OBJECTS};
use super::archive::stop_message;
use super::{ogs_mesh, ogs_protein};

pub(super) struct Layouts<'a> {
    pub(super) world: &'a [u8],
    pub(super) first: BTreeMap<&'a [u8], usize>,
}

pub(super) fn append(
    world: &[u8],
    mesh: &[u8],
    packed: bool,
    scene: &mut Scene,
    mut object: impl FnMut(&mut Scene, usize, usize, usize, Option<String>) -> Result<(), String>,
) -> Result<(), String> {
    let (layouts, instance) = read_header(world, packed).map_err(stop_message)?;
    let mut start = 0;
    let mut bodies = 0;
    for (ordinal, body) in tags(world, "Body").enumerate() {
        if ordinal >= MAX_OBJECTS {
            return Err("Fusion OGS body limit exceeded".into());
        }
        let body_start = body - tag_bytes("Body").len();
        if body_start <= start || body_start >= instance || world[body_start - 1] != 1 {
            return Err("unsupported Fusion OGS body location".into());
        }
        let mut header = Bytes::little(world).at(body);
        header.skip(43).map_err(stop_message)?;
        let first = scene.triangle_count();
        let first_vertex = scene.vertex_count();
        let material = parse_body(
            &world[start..body_start - 1],
            start,
            mesh,
            &layouts,
            packed,
            scene,
        )
        .map_err(|error| format!("OGS body {}: {}", ordinal + 1, stop_message(error)))?;
        if scene.triangle_count() > first {
            object(scene, ordinal, first, first_vertex, material)?;
            bodies += 1;
        }
        start = header.position();
    }
    if bodies == 0 {
        return Err("Fusion OGS cache has no visible BRep triangle meshes".into());
    }
    Ok(())
}

pub(super) fn check_version(world: &[u8], packed: bool) -> Parse<()> {
    let mut header = Bytes::little(world);
    tag(&mut header, "ARenderList")?;
    if !world.ends_with(&tag_bytes("WorldSerializerEndMark")) {
        return Err(unsupported());
    }
    let version = tags(&world[..world.len().min(1024)], "GraphicsGlobalVersion")
        .next()
        .ok_or_else(unsupported)?;
    let mut header = Bytes::little(world).at(version);
    expect(&mut header, &1u32.to_le_bytes())?;
    tag(&mut header, "OGSBlobVersion")?;
    expect(&mut header, &[0; 4])?;
    if packed && world[header.position()..].starts_with(&tag_bytes("PhotoBooth")) {
        tag(&mut header, "PhotoBooth")?;
    } else {
        tag(&mut header, "RiverRubicon")?;
    }
    expect(&mut header, &[0; 4])?;

    Ok(())
}

fn read_header(world: &[u8], packed: bool) -> Parse<(Layouts<'_>, usize)> {
    check_version(world, packed)?;
    let mut instances = tags(world, "Instance");
    let instance = instances.next().ok_or_else(unsupported)? - tag_bytes("Instance").len();
    if instances.next().is_some() {
        return Err(unsupported());
    }
    check_root_instance(world, instance, packed)?;

    let mut layouts = BTreeMap::new();
    if !packed {
        for offset in tags(world, "VertexFormat") {
            let mut reference = Bytes::little(world).at(offset);
            layouts
                .entry(identifier(&mut reference, false)?)
                .or_insert(reference.position());
            if layouts.len() > MAX_OBJECTS {
                return Err(Stop::limit("Fusion OGS vertex format limit exceeded"));
            }
        }
    }
    Ok((
        Layouts {
            world,
            first: layouts,
        },
        instance,
    ))
}

pub(super) fn check_root_instance(world: &[u8], instance: usize, packed: bool) -> Parse<()> {
    let transform = tags(&world[..instance], "TransformAttribute")
        .last()
        .ok_or_else(unsupported)?;
    let mut attrs = Bytes::little(world).at(transform);
    check_identity(&mut attrs)?;
    identifier(&mut attrs, packed)?;
    attrs.skip(28)?;
    expect(&mut attrs, &[1])?;
    if attrs.position() != instance {
        return Err(unsupported());
    }
    Ok(())
}

pub(super) fn check_identity(attrs: &mut Bytes<'_>) -> Parse<()> {
    expect(attrs, &[0; 5])?;
    for i in 0..16 {
        let value = f32::from_bits(attrs.u32()?);
        if value != if i % 5 == 0 { 1.0 } else { 0.0 } {
            return Err(Stop::unsupported(
                "non-identity Fusion OGS instance transform",
            ));
        }
    }
    expect(attrs, &[0; 2])
}

fn parse_body(
    body: &[u8],
    absolute: usize,
    mesh: &[u8],
    layouts: &Layouts<'_>,
    packed: bool,
    scene: &mut Scene,
) -> Parse<Option<String>> {
    let mut groups = tags(body, "Faces")
        .filter(|&offset| body.get(offset + 41..offset + 45) == Some(&16u32.to_le_bytes()));
    let faces = groups.next().ok_or_else(unsupported)?;
    if groups.next().is_some() {
        return Err(unsupported());
    }
    let group = tags(&body[..faces], "GroupNode")
        .last()
        .ok_or_else(unsupported)?;
    let mut node = Bytes::little(body).at(group);
    let body_id = identifier(&mut node, packed)?;

    let mut input = Bytes::little(body).at(faces + 29);
    expect(&mut input, &3u32.to_le_bytes())?;
    input.skip(12)?;
    let face_count = input.size(4)?;
    if face_count == 0 || face_count > input.remaining() / 147 {
        return Err(unsupported());
    }
    input.skip(36)?;
    let mut stored_faces = 0;
    let mut previous_end = None;
    for face in 0..face_count {
        expect(&mut input, &[1])?;
        tag(&mut input, "Face")?;
        input.skip(46)?;
        let stored = input.u8()?;
        match stored {
            0 => expect(&mut input, &[0; 2])?,
            8 if packed => {
                ogs_mesh::append_packed(&mut input, mesh, &mut previous_end, scene)?;
                stored_faces += 1;
            }
            8 => {
                expect(&mut input, &[0, 0, 0, 0, 0, 0, 1])?;
                ogs_mesh::append(&mut input, absolute, mesh, layouts, scene)?;
                expect(&mut input, &[0; 5])?;
                stored_faces += 1;
            }
            _ => return Err(unsupported()),
        }
        let trailer = if face + 1 < face_count {
            85
        } else if stored == 8 {
            125
        } else {
            77
        };
        input.skip(if packed && stored == 8 {
            trailer - 48
        } else {
            trailer
        })?;
    }
    expect(&mut input, &[0])?;
    let hidden = body[input.position()..].starts_with(&tag_bytes("VisibilityAttribute"));
    if hidden {
        tag(&mut input, "VisibilityAttribute")?;
        expect(&mut input, &[15, 0, 0, 0, 1, 0])?;
    }
    if stored_faces != if hidden { 0 } else { face_count } {
        return Err(unsupported());
    }
    tag(&mut input, "TextureMappingAttribute")?;
    expect(&mut input, &[0, 0, 0, 0, 0, 1])?;
    tag(&mut input, "FusionAssetName")?;
    input.skip(727)?;
    if identifier(&mut input, packed)? != body_id {
        return Err(unsupported());
    }
    let material = if (hidden && !packed)
        || (packed && body[input.position()..].starts_with(&[0, 0, 0, 0, 1]))
    {
        expect(&mut input, &[0, 0, 0, 0, 1])?;
        None
    } else {
        expect(&mut input, &[1, 0, 0, 0, 1])?;
        expect(&mut input, &32u32.to_le_bytes())?;
        expect(&mut input, &[0; 8])?;
        expect(&mut input, &1u32.to_le_bytes())?;
        tag(&mut input, "FProteinEffectAttribute")?;
        expect(&mut input, &[2, 0, 0, 0, 1])?;
        let material = input.size(4)?;
        if material > input.remaining() / 2 {
            return Err(unsupported());
        }
        let id = ogs_protein::world_guid(input.take(material * 2)?);
        expect(&mut input, &1u32.to_le_bytes())?;
        expect(&mut input, &16u32.to_le_bytes())?;
        expect(&mut input, &[1])?;
        id
    };
    if input.remaining() != 23 {
        return Err(unsupported());
    }
    Ok(material)
}

pub(super) fn unsupported() -> Stop {
    Stop::unsupported("unsupported Fusion OGS world or mesh record")
}

pub(super) fn expect(input: &mut Bytes<'_>, expected: &[u8]) -> Parse<()> {
    if input.take(expected.len())? == expected {
        Ok(())
    } else {
        Err(unsupported())
    }
}

pub(super) fn tag(input: &mut Bytes<'_>, name: &str) -> Parse<()> {
    expect(input, &tag_bytes(name))
}

pub(super) fn identifier<'a>(input: &mut Bytes<'a>, packed: bool) -> Parse<&'a [u8]> {
    let len = input.size(4)?;
    if !(3..=18).contains(&len) {
        return Err(unsupported());
    }
    let text = input.take(len * 2)?;
    let digits = if packed && len == 16 {
        text
    } else {
        text.strip_prefix(b"0\0x\0").ok_or_else(unsupported)?
    };
    if !digits
        .chunks_exact(2)
        .all(|pair| pair[1] == 0 && pair[0].is_ascii_hexdigit())
    {
        return Err(unsupported());
    }
    Ok(text)
}

pub(super) fn tags<'a>(mut data: &'a [u8], name: &str) -> impl Iterator<Item = usize> + 'a {
    let needle = tag_bytes(name);
    let mut start = 0;
    std::iter::from_fn(move || {
        let length = find(data, &needle)? + needle.len();
        start += length;
        data = &data[length..];
        Some(start)
    })
}

pub(super) fn tag_bytes(name: &str) -> Vec<u8> {
    let mut bytes = (name.len() as u32).to_le_bytes().to_vec();
    bytes.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}
