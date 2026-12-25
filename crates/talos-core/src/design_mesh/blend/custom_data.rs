use super::super::Result;
use super::archive::{Archive, Record};
use super::polygons::count;

const MAX_LAYERS: usize = 1_024;
const CD_MVERT: i32 = 0;
const CD_PROP_INT32: i32 = 11;
const CD_PROP_FLOAT3: i32 = 48;

fn find_layer(
    archive: &Archive<'_>,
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
        for layer in archive.array(layers_ptr, "CustomDataLayer", layer_count)? {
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
    archive: &Archive<'_>,
    mesh: Record<'_, '_>,
    names: &[&str],
    expected_len: usize,
) -> Result<Option<u64>> {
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
    for attr in archive.array(attr_ptr, "Attribute", attr_count)? {
        if !names.contains(&attr.cstr("name")?.as_str()) {
            continue;
        }
        if attr.has("storage_type") && attr.i32("storage_type")? != 0 {
            continue;
        }
        let array = if attr.is_pointer("data")? {
            let ptr = attr.pointer(&["data"])?;
            if ptr == 0 {
                continue;
            }
            archive.record_at(ptr, "AttributeArray")?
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
            return Ok(Some(data_ptr));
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

pub(super) fn read_positions(
    archive: &Archive<'_>,
    mesh: Record<'_, '_>,
    vertex_count: usize,
) -> Result<Vec<[f64; 3]>> {
    if mesh.has("mvert") {
        let ptr = mesh.pointer(&["mvert"])?;
        if ptr != 0 {
            return archive
                .array(ptr, "MVert", vertex_count)?
                .map(|vertex| vertex.float_array::<3>("co").map(|xyz| xyz.map(f64::from)))
                .collect();
        }
    }
    if let Some((layer_type, ptr)) = find_layer(
        archive,
        mesh,
        &["vdata", "vert_data"],
        &["position", ".position"],
        &[CD_PROP_FLOAT3, CD_MVERT],
    )? {
        if layer_type == CD_MVERT {
            if let Ok(iter) = archive.array(ptr, "MVert", vertex_count) {
                return iter
                    .map(|vertex| vertex.float_array::<3>("co").map(|xyz| xyz.map(f64::from)))
                    .collect();
            }
        }
        return Ok(floats_to_points(archive.raw_floats(ptr, vertex_count * 3)?));
    }
    if let Some(ptr) = find_attribute(archive, mesh, &["position", ".position"], vertex_count)? {
        return Ok(floats_to_points(archive.raw_floats(ptr, vertex_count * 3)?));
    }
    Err("Blender mesh has no supported vertex position storage".into())
}

pub(super) fn read_corner_verts(
    archive: &Archive<'_>,
    mesh: Record<'_, '_>,
    loop_count: usize,
) -> Result<Vec<i32>> {
    if let Some((_, ptr)) = find_layer(
        archive,
        mesh,
        &["ldata", "corner_data"],
        &[".corner_vert"],
        &[CD_PROP_INT32],
    )? {
        return archive.raw_i32s(ptr, loop_count);
    }
    if let Some(ptr) = find_attribute(archive, mesh, &[".corner_vert"], loop_count)? {
        return archive.raw_i32s(ptr, loop_count);
    }
    Err("Blender mesh is missing the .corner_vert attribute".into())
}

pub(super) fn read_material_indices(
    archive: &Archive<'_>,
    mesh: Record<'_, '_>,
    face_count: usize,
) -> Result<Option<Vec<i32>>> {
    if let Some((_, ptr)) = find_layer(
        archive,
        mesh,
        &["pdata", "face_data"],
        &["material_index"],
        &[CD_PROP_INT32],
    )? {
        return archive.raw_i32s(ptr, face_count).map(Some);
    }
    if let Some(ptr) = find_attribute(archive, mesh, &["material_index"], face_count)? {
        return archive.raw_i32s(ptr, face_count).map(Some);
    }
    Ok(None)
}
