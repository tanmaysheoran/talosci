use super::super::{Result, Scene, MAX_OBJECTS};
use super::archive::{Archive, Block, Record};
use super::failure::{Failure, LeftOut};
use super::materials;
use super::polygons::{count, Mesh};
use super::transform::{Matrix, Placements};
use super::visibility::Visibility;
use serde_json::json;
use std::collections::HashMap;

const MAX_SLOTS: usize = 256;
const MAX_DISCARDED_WORK: usize = 4_000_000;
const MATERIAL_WORK: usize = 4_000;
const DEFAULT_COLOR: [f32; 3] = [0.7; 3];
const MESH_OBJECT: u32 = 1;

struct Slots {
    mesh: Vec<u64>,
    object: Vec<u64>,
    overrides: Vec<bool>,
}

impl Slots {
    fn read(object: Record<'_, '_>, mesh: Record<'_, '_>) -> Result<Self> {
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
            mesh.pointer_array(mesh.pointer(&["mat"])?, mesh_count)?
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
                object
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
            object.pointer_array(object_pointer, object_count)?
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
            .ok_or_else(|| "its faces use a material slot that the mesh does not have".into())
    }
}

struct Part {
    address: u64,
    name: String,
    mesh_name: String,
    slots: Slots,
    transform: Matrix,
    hidden: bool,
}

pub(super) struct Objects<'s, 'a> {
    archive: &'s Archive<'a>,
    visibility: Visibility,
    placements: Placements<'s, 'a>,
    left_out: LeftOut,
    unreadable_meshes: HashMap<u64, String>,
    source_vertices: usize,
    discarded_work: usize,
    emitted: usize,
}

impl<'s, 'a> Objects<'s, 'a> {
    pub fn new(archive: &'s Archive<'a>) -> Self {
        Self {
            archive,
            visibility: Visibility::read(archive),
            placements: Placements::new(archive),
            left_out: LeftOut::default(),
            unreadable_meshes: HashMap::new(),
            source_vertices: 0,
            discarded_work: 0,
            emitted: 0,
        }
    }

    pub fn full(&self) -> bool {
        self.emitted >= MAX_OBJECTS
    }

    pub fn finish(self, scene: &mut Scene) -> Result<()> {
        self.left_out.report(scene)
    }

    pub fn add(&mut self, block: Block<'a>, scene: &mut Scene) -> Result<()> {
        let object = match self.archive.record(block, "Object") {
            Ok(object) => object,
            Err(reason) => {
                self.left_out.add(None, &reason);
                return Ok(());
            }
        };
        match object.uint("type") {
            Ok(MESH_OBJECT) => {}
            Ok(0 | 10 | 11) => return Ok(()),
            Ok(_) => {
                scene.warn("Non-mesh objects are omitted.");
                return Ok(());
            }
            Err(reason) => {
                self.left_out.add(object.id(b"OB").ok(), &reason);
                return Ok(());
            }
        }
        let checkpoint = scene.checkpoint();
        let emitted = self.emitted;
        let mut work = 0;
        match self.render(block.address, object, &mut work, scene) {
            Ok(()) => return Ok(()),
            Err(Failure::File(reason)) => return Err(reason),
            Err(Failure::Object(reason)) => {
                self.left_out.add(object.id(b"OB").ok(), &reason);
            }
        }
        scene.rollback(&checkpoint);
        self.emitted = emitted;
        self.discard(work)
    }

    fn discard(&mut self, work: usize) -> Result<()> {
        self.discarded_work = self.discarded_work.saturating_add(work);
        if self.discarded_work > MAX_DISCARDED_WORK {
            return Err("Blender objects that cannot be shown exceed the scene work limit".into());
        }
        Ok(())
    }

    fn render(
        &mut self,
        address: u64,
        object: Record<'s, 'a>,
        work: &mut usize,
        scene: &mut Scene,
    ) -> std::result::Result<(), Failure> {
        let mesh_address = object.pointer(&["data"])?;
        if self.archive.is_linked(mesh_address) || object.pointer(&["id", "lib"])? != 0 {
            scene.warn("Linked-library mesh objects are unavailable; linked files are not opened.");
            return Ok(());
        }
        let block = self.archive.resolve(mesh_address, b"ME\0\0")?;
        let record = self.archive.record(block, "Mesh")?;
        if record.pointer(&["id", "lib"])? != 0 {
            scene.warn("Linked-library meshes are unavailable; linked files are not opened.");
            return Ok(());
        }
        if !Mesh::has_faces(record)? {
            scene.warn("Mesh objects without polygon faces are omitted.");
            return Ok(());
        }
        self.archive.resolve(address, b"OB\0\0")?;
        let part = Part {
            address,
            name: object.id(b"OB")?,
            mesh_name: record.id(b"ME")?,
            slots: Slots::read(object, record)?,
            transform: self.placements.read(address, object)?,
            hidden: self.visibility.hides(address, object),
        };
        if let Some(reason) = self.unreadable_meshes.get(&mesh_address) {
            return Err(reason.as_str().into());
        }
        let mut source_vertices = self.source_vertices;
        let mesh = match Mesh::read(self.archive, record, &mut source_vertices, scene) {
            Err(Failure::Object(reason)) => {
                self.unreadable_meshes.insert(mesh_address, reason.clone());
                return Err(reason.into());
            }
            decoded => decoded?,
        };
        *work = mesh.vertices.len() + mesh.polygon_count;
        if mesh.materials.is_empty() {
            scene.warn("Mesh objects without polygon faces are omitted.");
            return self.discard(*work).map_err(Failure::File);
        }
        self.emit(&part, &mesh, work, scene)?;
        self.source_vertices = source_vertices;
        Ok(())
    }

    fn emit(
        &mut self,
        part: &Part,
        mesh: &Mesh,
        work: &mut usize,
        scene: &mut Scene,
    ) -> std::result::Result<(), Failure> {
        let mut materials = Vec::with_capacity(mesh.materials.len());
        for &slot in mesh.materials.keys() {
            *work += MATERIAL_WORK;
            materials.push(materials::read(
                self.archive,
                part.slots.address(slot)?,
                scene,
            )?);
        }
        for ((&slot, triangles), material) in mesh.materials.iter().zip(materials) {
            if self.full() {
                scene.warn("Scene object limit reached; remaining mesh slots are omitted.");
                return Ok(());
            }
            let color = material.as_ref().map_or(DEFAULT_COLOR, |m| m.color);
            let first = scene.triangle_count();
            let mut vertices = HashMap::new();
            for triangle in triangles {
                let mut output = [0; 3];
                for (corner, &vertex) in output.iter_mut().zip(triangle) {
                    *corner = if let Some(&index) = vertices.get(&vertex) {
                        index
                    } else {
                        let position = part.transform.apply(mesh.vertices[vertex as usize]);
                        if position.iter().any(|&value| !(value as f32).is_finite()) {
                            return Err("one of its vertices has no finite position".into());
                        }
                        let index = scene.vertex(position, Some(color)).map_err(Failure::File)?;
                        vertices.insert(vertex, index);
                        index
                    };
                }
                if part.transform.reflected {
                    output.swap(1, 2);
                }
                scene.triangle(output).map_err(Failure::File)?;
            }
            let mut properties = serde_json::Map::from_iter([
                ("blender_version".into(), json!(self.archive.version)),
                ("object_name".into(), json!(part.name)),
                ("mesh_name".into(), json!(part.mesh_name)),
                ("material_slot".into(), json!(slot)),
                ("source_vertex_count".into(), json!(mesh.vertices.len())),
                ("source_polygon_count".into(), json!(mesh.polygon_count)),
                ("world_x".into(), json!(part.transform.matrix[0][3])),
                ("world_y".into(), json!(part.transform.matrix[1][3])),
                ("world_z".into(), json!(part.transform.matrix[2][3])),
            ]);
            if part.hidden {
                properties.insert("viewport_hidden".into(), json!(true));
            }
            if let Some(material) = &material {
                properties.extend([
                    ("diffuse_r".into(), json!(material.raw[0])),
                    ("diffuse_g".into(), json!(material.raw[1])),
                    ("diffuse_b".into(), json!(material.raw[2])),
                    ("diffuse_alpha".into(), json!(material.alpha)),
                ]);
            }
            let material = material.map(|m| m.name);
            let label = if mesh.materials.len() > 1 {
                let slot_label = material
                    .clone()
                    .unwrap_or_else(|| format!("Slot {}", slot + 1));
                format!("{} — {slot_label}", part.name)
            } else {
                part.name.clone()
            };
            let id = format!("object:{:x}:slot:{slot}", part.address);
            scene
                .object(id, label, first, material, properties)
                .map_err(Failure::File)?;
            self.emitted += 1;
        }
        Ok(())
    }
}
