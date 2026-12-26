use super::super::Result;
use super::archive::Record;
use super::polygons::count;

const MAX_LAYERS: usize = 1_024;
const CD_MVERT: i32 = 0;
const CD_PROP_INT32: i32 = 11;
const CD_PROP_FLOAT3: i32 = 48;
const STORED_ARRAY: i32 = 0;
const STORED_SINGLE: i32 = 1;

enum Stored {
    Each(u64),
    Single(u64),
}

impl Stored {
    fn each(self) -> Result<u64> {
        match self {
            Self::Each(address) => Ok(address),
            Self::Single(_) => Err("unsupported single-value Blender mesh attribute".into()),
        }
    }
}

fn find_layer(
    mesh: Record<'_, '_>,
    fields: &[&str],
    names: &[&str],
    types: &[i32],
) -> Result<Option<(i32, u64)>> {
    for field in fields {
        if !mesh.has(field) {
            continue;
        }
        let data = mesh.substruct(field)?;
        let layer_count = count(data, "totlayer", MAX_LAYERS)?;
        let layers_ptr = data.pointer(&["layers"])?;
        if layer_count == 0 || layers_ptr == 0 {
            continue;
        }
        for layer in data.array(layers_ptr, "CustomDataLayer", layer_count)? {
            let layer_type = layer.i32("type")?;
            if !types.contains(&layer_type) {
                continue;
            }
            let name = layer.cstr("name")?;
            if !names.contains(&name.as_str()) {
                continue;
            }
            let ptr = layer.pointer(&["data"])?;
            if ptr != 0 {
                return Ok(Some((layer_type, ptr)));
            }
        }
    }
    Ok(None)
}

fn find_attribute(
    mesh: Record<'_, '_>,
    names: &[&str],
    expected_len: usize,
) -> Result<Option<Stored>> {
    if !mesh.has("attribute_storage") {
        return Ok(None);
    }
    let storage = mesh.substruct("attribute_storage")?;
    if !storage.has("dna_attributes_num") || !storage.has("dna_attributes") {
        return Ok(None);
    }
    let attr_count = count(storage, "dna_attributes_num", MAX_LAYERS)?;
    let attr_ptr = storage.pointer(&["dna_attributes"])?;
    if attr_count == 0 || attr_ptr == 0 {
        return Ok(None);
    }
    for attr in storage.array(attr_ptr, "Attribute", attr_count)? {
        if !names.contains(&attr.cstr("name")?.as_str()) {
            continue;
        }
        let storage_type = if attr.has("storage_type") {
            attr.i32("storage_type")?
        } else {
            STORED_ARRAY
        };
        if storage_type == STORED_SINGLE {
            let single = attr.record_at(attr.pointer(&["data"])?, "AttributeSingle")?;
            return Ok(Some(Stored::Single(single.pointer(&["data"])?)));
        }
        if storage_type != STORED_ARRAY {
            return Err("unsupported Blender attribute storage".into());
        }
        let array = if attr.is_pointer("data")? {
            let ptr = attr.pointer(&["data"])?;
            if ptr == 0 {
                continue;
            }
            attr.record_at(ptr, "AttributeArray")?
        } else {
            attr.substruct("data")?
        };
        if array.has("size") {
            let size = array.i32("size")?;
            if size < 0 || size as usize != expected_len {
                return Err("Blender attribute array size does not match mesh count".into());
            }
        }
        let data_ptr = array.pointer(&["data"])?;
        if data_ptr != 0 {
            return Ok(Some(Stored::Each(data_ptr)));
        }
    }
    Ok(None)
}

fn floats_to_points(floats: Vec<f32>) -> Vec<[f64; 3]> {
    floats
        .chunks_exact(3)
        .map(|xyz| [f64::from(xyz[0]), f64::from(xyz[1]), f64::from(xyz[2])])
        .collect()
}

pub(super) fn read_positions(mesh: Record<'_, '_>, vertex_count: usize) -> Result<Vec<[f64; 3]>> {
    if mesh.has("mvert") {
        let ptr = mesh.pointer(&["mvert"])?;
        if ptr != 0 {
            return mesh
                .array(ptr, "MVert", vertex_count)?
                .map(|vertex| vertex.float_array::<3>("co").map(|xyz| xyz.map(f64::from)))
                .collect();
        }
    }
    if let Some((layer_type, ptr)) = find_layer(
        mesh,
        &["vdata", "vert_data"],
        &["position", ".position"],
        &[CD_PROP_FLOAT3, CD_MVERT],
    )? {
        if layer_type == CD_MVERT {
            if let Ok(iter) = mesh.array(ptr, "MVert", vertex_count) {
                return iter
                    .map(|vertex| vertex.float_array::<3>("co").map(|xyz| xyz.map(f64::from)))
                    .collect();
            }
        }
        return Ok(floats_to_points(mesh.raw_floats(ptr, vertex_count * 3)?));
    }
    if let Some(stored) = find_attribute(mesh, &["position", ".position"], vertex_count)? {
        let floats = mesh.raw_floats(stored.each()?, vertex_count * 3)?;
        return Ok(floats_to_points(floats));
    }
    Err("Blender mesh has no supported vertex position storage".into())
}

pub(super) fn read_corner_verts(mesh: Record<'_, '_>, loop_count: usize) -> Result<Vec<i32>> {
    if let Some((_, ptr)) = find_layer(
        mesh,
        &["ldata", "corner_data"],
        &[".corner_vert"],
        &[CD_PROP_INT32],
    )? {
        return mesh.raw_i32s(ptr, loop_count);
    }
    if let Some(stored) = find_attribute(mesh, &[".corner_vert"], loop_count)? {
        return mesh.raw_i32s(stored.each()?, loop_count);
    }
    Err("Blender mesh is missing the .corner_vert attribute".into())
}

pub(super) fn read_material_indices(
    mesh: Record<'_, '_>,
    face_count: usize,
) -> Result<Option<Vec<i32>>> {
    if let Some((_, ptr)) = find_layer(
        mesh,
        &["pdata", "face_data"],
        &["material_index"],
        &[CD_PROP_INT32],
    )? {
        return mesh.raw_i32s(ptr, face_count).map(Some);
    }
    match find_attribute(mesh, &["material_index"], face_count)? {
        Some(Stored::Each(address)) => mesh.raw_i32s(address, face_count).map(Some),
        Some(Stored::Single(address)) => Ok(Some(vec![mesh.raw_i32s(address, 1)?[0]; face_count])),
        None => Ok(None),
    }
}
