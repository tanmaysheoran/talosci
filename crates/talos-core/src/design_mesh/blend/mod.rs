mod archive;
mod dna;
mod polygons;

use self::archive::{Archive, Record};
use self::polygons::{count, Mesh};
use super::{Result, Scene, MAX_INPUT};
use flate2::read::MultiGzDecoder;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;

const MAX_SLOTS: usize = 256;
const DEFAULT_COLOR: [f32; 3] = [0.7; 3];

fn unpack(bytes: &[u8]) -> Result<Cow<'_, [u8]>> {
    if bytes.len() > MAX_INPUT {
        return Err("Blender input exceeds the scene limit".into());
    }
    if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return Err(
            "Zstandard-wrapped Blender projects are unsupported by the legacy mesh scene reader"
                .into(),
        );
    }
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut out = Vec::new();
    MultiGzDecoder::new(bytes)
        .take(MAX_INPUT as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|error| format!("invalid Blender gzip stream: {error}"))?;
    if out.len() > MAX_INPUT {
        return Err("expanded Blender input exceeds the scene limit".into());
    }
    Ok(Cow::Owned(out))
}

struct Material {
    name: String,
    raw: [f32; 3],
    color: [f32; 3],
    alpha: f32,
}

fn material(archive: &Archive<'_>, address: u64, scene: &mut Scene) -> Result<Option<Material>> {
    if address == 0 {
        return Ok(None);
    }
    if archive.is_linked(address) {
        scene.warn("Linked-library materials are unavailable; linked files are not opened.");
        return Ok(None);
    }
    let record = archive.record(archive.resolve(address, b"MA\0\0")?, "Material")?;
    if record.pointer(&["id", "lib"])? != 0 {
        scene.warn("Linked-library materials are unavailable; linked files are not opened.");
        return Ok(None);
    }
    if record.has("use_nodes") && record.uint("use_nodes")? != 0 {
        scene.warn("Material node graphs are not evaluated; stored diffuse colors are shown.");
    }
    if record.has("mtex") && record.nonzero_pointers("mtex")? {
        scene.warn("Texture slots are not sampled; stored diffuse colors are shown.");
    }
    let raw = [
        record.float_array::<1>("r")?[0],
        record.float_array::<1>("g")?[0],
        record.float_array::<1>("b")?[0],
    ];
    let alpha = record.float_array::<1>("alpha")?[0];
    if alpha != 1.0 {
        scene.warn(
            "Material transparency is recorded as a property; the preview surface is opaque.",
        );
    }
    Ok(Some(Material {
        name: record.id(b"MA")?,
        raw,
        color: raw.map(|channel| channel.clamp(0.0, 1.0)),
        alpha,
    }))
}

struct Slots {
    mesh: Vec<u64>,
    object: Vec<u64>,
    overrides: Vec<bool>,
}

impl Slots {
    fn read(archive: &Archive<'_>, object: Record<'_, '_>, mesh: Record<'_, '_>) -> Result<Self> {
        let mesh_count = count(mesh, "totcol", MAX_SLOTS)?;
        let object_count = count(object, "totcol", MAX_SLOTS)?;
        let mesh = archive.pointer_array(mesh.pointer(&["mat"])?, mesh_count)?;
        let object_pointer = object.pointer(&["mat"])?;
        let overrides = if object_count == 0 {
            Vec::new()
        } else if object.has("matbits") {
            let address = object.pointer(&["matbits"])?;
            if address == 0 {
                vec![false; object_count]
            } else {
                archive
                    .raw_data(address, object_count)?
                    .iter()
                    .map(|&byte| byte != 0)
                    .collect()
            }
        } else {
            let mask = object.uint("colbits")?;
            (0..object_count)
                .map(|slot| mask.checked_shr(slot as u32).unwrap_or(0) & 1 != 0)
                .collect()
        };
        let object = if overrides.iter().any(|&is_override| is_override) {
            archive.pointer_array(object_pointer, object_count)?
        } else {
            Vec::new()
        };
        Ok(Self {
            mesh,
            object,
            overrides,
        })
    }

    fn address(&self, slot: u32) -> Result<u64> {
        let slot = slot as usize;
        if self.overrides.get(slot) == Some(&true) {
            return Ok(self.object[slot]);
        }
        if slot == 0 && self.mesh.is_empty() {
            return Ok(0);
        }
        self.mesh
            .get(slot)
            .copied()
            .ok_or_else(|| "Blender face references an absent material slot".into())
    }
}

struct Matrix {
    raw: [f64; 16],
    reflected: bool,
}

impl Matrix {
    fn read(object: Record<'_, '_>) -> Result<Self> {
        let raw = object.float_array::<16>("obmat")?.map(f64::from);
        if [raw[3], raw[7], raw[11], raw[15]] != [0.0, 0.0, 0.0, 1.0] {
            return Err("Blender object has no supported saved affine placement".into());
        }
        let determinant = raw[0] * (raw[5] * raw[10] - raw[6] * raw[9])
            + raw[1] * (raw[6] * raw[8] - raw[4] * raw[10])
            + raw[2] * (raw[4] * raw[9] - raw[5] * raw[8]);
        Ok(Self {
            raw,
            reflected: determinant < 0.0,
        })
    }

    fn apply(&self, point: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| {
            self.raw[i] * point[0]
                + self.raw[4 + i] * point[1]
                + self.raw[8 + i] * point[2]
                + self.raw[12 + i]
        })
    }
}

fn render_object(
    archive: &Archive<'_>,
    object_address: u64,
    object: Record<'_, '_>,
    source_vertices: &mut usize,
    scene: &mut Scene,
) -> Result<()> {
    let address = object.pointer(&["data"])?;
    if archive.is_linked(address) || object.pointer(&["id", "lib"])? != 0 {
        scene.warn("Linked-library mesh objects are unavailable; linked files are not opened.");
        return Ok(());
    }
    let record = archive.record(archive.resolve(address, b"ME\0\0")?, "Mesh")?;
    if record.pointer(&["id", "lib"])? != 0 {
        scene.warn("Linked-library meshes are unavailable; linked files are not opened.");
        return Ok(());
    }
    let mesh = Mesh::read(archive, record, source_vertices)?;
    if mesh.polygon_count == 0 {
        scene.warn("Mesh objects without polygon faces are omitted.");
        return Ok(());
    }
    let transform = Matrix::read(object)?;
    let name = object.id(b"OB")?;
    let mesh_name = record.id(b"ME")?;
    let slots = Slots::read(archive, object, record)?;
    let multiple = mesh.materials.len() > 1;
    for (slot, triangles) in mesh.materials {
        let material = material(archive, slots.address(slot)?, scene)?;
        let color = material.as_ref().map_or(DEFAULT_COLOR, |m| m.color);
        let first = scene.triangle_count();
        let mut vertices = HashMap::new();
        for triangle in triangles {
            let mut output = [0; 3];
            for (corner, vertex) in output.iter_mut().zip(triangle) {
                *corner = if let Some(&index) = vertices.get(&vertex) {
                    index
                } else {
                    let index = scene
                        .vertex(transform.apply(mesh.vertices[vertex as usize]), Some(color))?;
                    vertices.insert(vertex, index);
                    index
                };
            }
            if transform.reflected {
                output.swap(1, 2);
            }
            scene.triangle(output)?;
        }
        let mut properties = serde_json::Map::from_iter([
            ("blender_version".into(), json!(archive.version)),
            ("object_name".into(), json!(name)),
            ("mesh_name".into(), json!(mesh_name)),
            ("material_slot".into(), json!(slot)),
            ("source_vertex_count".into(), json!(mesh.vertices.len())),
            ("source_polygon_count".into(), json!(mesh.polygon_count)),
            ("world_x".into(), json!(transform.raw[12])),
            ("world_y".into(), json!(transform.raw[13])),
            ("world_z".into(), json!(transform.raw[14])),
        ]);
        if let Some(material) = &material {
            properties.extend([
                ("diffuse_r".into(), json!(material.raw[0])),
                ("diffuse_g".into(), json!(material.raw[1])),
                ("diffuse_b".into(), json!(material.raw[2])),
                ("diffuse_alpha".into(), json!(material.alpha)),
            ]);
        }
        let material = material.map(|m| m.name);
        let label = if multiple {
            let slot_label = material
                .clone()
                .unwrap_or_else(|| format!("Slot {}", slot + 1));
            format!("{name} — {slot_label}")
        } else {
            name.clone()
        };
        scene.object(
            format!("object:{object_address:x}:slot:{slot}"),
            label,
            first,
            material,
            properties,
        )?;
    }
    Ok(())
}

/// Read local, saved surface meshes from a legacy Blender project without evaluating its scene.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    let input = unpack(bytes)?;
    let archive = Archive::parse(&input)?;
    let mut scene = Scene::new(
        "Blender SDNA: local base meshes and saved world transforms",
        Some("Blender unit"),
    );
    scene.warn("Stored mesh objects are shown across the file; scene visibility, modifiers, animation and scripts are not evaluated.");
    scene.warn("Diffuse colors are displayed as legacy RGB swatches; render color management is not applied.");
    let mut source_vertices = 0;
    for block in &archive.blocks {
        match &block.code {
            b"LI\0\0" | b"ID\0\0" => scene.warn("Linked Blender files are not opened."),
            b"IM\0\0" => {
                scene.warn("Image textures are not sampled and external images are not opened.")
            }
            b"OB\0\0" => {
                let object = archive.record(*block, "Object")?;
                match object.uint("type")? {
                    1 => render_object(
                        &archive,
                        block.address,
                        object,
                        &mut source_vertices,
                        &mut scene,
                    )?,
                    0 | 10 | 11 => {}
                    _ => scene.warn("Non-mesh objects are omitted."),
                }
            }
            _ => {}
        }
    }
    scene.finish()
}
