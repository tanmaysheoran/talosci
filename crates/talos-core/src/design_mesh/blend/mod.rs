mod archive;
mod custom_data;
mod dna;
mod materials;
mod polygons;
mod record;
mod triangulate;

use self::archive::{Archive, Record};
use self::polygons::{count, Mesh};
use super::{Result, Scene, MAX_OBJECTS};
use flate2::read::MultiGzDecoder;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;

const MAX_BLEND_INPUT: usize = 64 * 1024 * 1024;
const ZSTD_WINDOW_LOG: u32 = 27;
const MAX_SLOTS: usize = 256;
const DEFAULT_COLOR: [f32; 3] = [0.7; 3];

fn unpack(bytes: &[u8]) -> Result<Cow<'_, [u8]>> {
    if bytes.len() > MAX_BLEND_INPUT {
        return Err("Blender input exceeds the scene limit".into());
    }
    if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        let mut decoder = zstd::stream::read::Decoder::with_buffer(bytes)
            .map_err(|error| format!("invalid Blender zstd stream: {error}"))?;
        decoder
            .window_log_max(ZSTD_WINDOW_LOG)
            .map_err(|error| format!("invalid Blender zstd stream: {error}"))?;
        let mut out = Vec::new();
        decoder
            .take(MAX_BLEND_INPUT as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|error| format!("invalid Blender zstd stream: {error}"))?;
        if out.len() > MAX_BLEND_INPUT {
            return Err("expanded Blender input exceeds the scene limit".into());
        }
        return Ok(Cow::Owned(out));
    }
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut out = Vec::new();
    MultiGzDecoder::new(bytes)
        .take(MAX_BLEND_INPUT as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|error| format!("invalid Blender gzip stream: {error}"))?;
    if out.len() > MAX_BLEND_INPUT {
        return Err("expanded Blender input exceeds the scene limit".into());
    }
    Ok(Cow::Owned(out))
}

struct Slots {
    mesh: Vec<u64>,
    object: Vec<u64>,
    overrides: Vec<bool>,
}

impl Slots {
    fn read(archive: &Archive<'_>, object: Record<'_, '_>, mesh: Record<'_, '_>) -> Result<Self> {
        let mesh_count = if mesh.has("totcol") {
            count(mesh, "totcol", MAX_SLOTS)?
        } else {
            0
        };
        let object_count = if object.has("totcol") {
            count(object, "totcol", MAX_SLOTS)?
        } else {
            0
        };
        let mesh = if mesh_count > 0 && mesh.has("mat") {
            archive.pointer_array(mesh.pointer(&["mat"])?, mesh_count)?
        } else {
            Vec::new()
        };
        let object_pointer = if object.has("mat") {
            object.pointer(&["mat"])?
        } else {
            0
        };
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
        } else if object.has("colbits") {
            let mask = object.uint("colbits")?;
            (0..object_count)
                .map(|slot| mask.checked_shr(slot as u32).unwrap_or(0) & 1 != 0)
                .collect()
        } else {
            vec![false; object_count]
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
        let field = if object.has("object_to_world") {
            "object_to_world"
        } else {
            "obmat"
        };
        let raw = object.float_array::<16>(field)?.map(f64::from);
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
    object_count: &mut usize,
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
    let mesh = Mesh::read(archive, record, source_vertices, scene)?;
    if mesh.polygon_count == 0 || mesh.materials.is_empty() {
        scene.warn("Mesh objects without polygon faces are omitted.");
        return Ok(());
    }
    let transform = Matrix::read(object)?;
    let name = object.id(b"OB")?;
    let mesh_name = record.id(b"ME")?;
    let slots = Slots::read(archive, object, record)?;
    let multiple = mesh.materials.len() > 1;
    for (slot, triangles) in mesh.materials {
        if triangles.is_empty() {
            continue;
        }
        if *object_count >= MAX_OBJECTS {
            scene.warn("Scene object limit reached; remaining mesh slots are omitted.");
            return Ok(());
        }
        let material = materials::read(archive, slots.address(slot)?, scene)?;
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
        *object_count += 1;
    }
    Ok(())
}

/// Read local, saved surface meshes from a Blender project (2.48–5.x) without evaluating its scene.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    let input = unpack(bytes)?;
    let archive = Archive::parse(&input)?;
    let mut scene = Scene::new(
        "Blender SDNA: local base meshes and saved world transforms",
        Some("Blender unit"),
    )
    .with_up_axis("z");
    scene.warn("Stored mesh objects are shown across the file; scene visibility, modifiers, animation and scripts are not evaluated.");
    if archive.version < 280 {
        scene.warn("Diffuse colors are displayed as legacy RGB swatches; render color management is not applied.");
    } else {
        scene.warn("Principled BSDF base colors are converted to sRGB; procedural shaders and render color management are not applied.");
    }
    let mut source_vertices = 0;
    let mut object_count = 0;
    for block in &archive.blocks {
        if object_count >= MAX_OBJECTS {
            scene.warn("Scene object limit reached; remaining mesh slots are omitted.");
            break;
        }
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
                        &mut object_count,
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
