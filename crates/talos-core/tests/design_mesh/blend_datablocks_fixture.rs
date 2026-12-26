use crate::blend_modern_fixture::{catalog, sidx, Bytes, StructDef};

const PRIMS: &[(&str, u16)] = &[
    ("void", 0),
    ("char", 1),
    ("int8_t", 1),
    ("short", 2),
    ("int", 4),
    ("int64_t", 8),
    ("float", 4),
];
const STRUCTS: &[StructDef<'_>] = &[
    ("ID", &[("void", "*lib"), ("char", "name[66]")]),
    ("ListBase", &[("void", "*first"), ("void", "*last")]),
    ("AttributeArray", &[("void", "*data"), ("int64_t", "size")]),
    ("AttributeSingle", &[("void", "*data")]),
    (
        "Attribute",
        &[
            ("char", "*name"),
            ("int8_t", "storage_type"),
            ("void", "*data"),
        ],
    ),
    (
        "AttributeStorage",
        &[
            ("Attribute", "*dna_attributes"),
            ("int", "dna_attributes_num"),
        ],
    ),
    ("bNodeTree", &[("ListBase", "nodes")]),
    (
        "bNode",
        &[
            ("bNode", "*next"),
            ("char", "idname[64]"),
            ("ListBase", "inputs"),
        ],
    ),
    (
        "bNodeSocket",
        &[
            ("bNodeSocket", "*next"),
            ("char", "name[64]"),
            ("char", "identifier[64]"),
            ("void", "*default_value"),
        ],
    ),
    ("bNodeSocketValueRGBA", &[("float", "value[4]")]),
    (
        "Object",
        &[
            ("ID", "id"),
            ("short", "type"),
            ("short", "partype"),
            ("Object", "*parent"),
            ("void", "*data"),
            ("float", "loc[3]"),
            ("float", "size[3]"),
            ("float", "rot[3]"),
            ("float", "parentinv[4][4]"),
            ("ListBase", "constraints"),
            ("short", "rotmode"),
            ("char", "restrictflag"),
        ],
    ),
    (
        "Mesh",
        &[
            ("ID", "id"),
            ("Material", "**mat"),
            ("AttributeStorage", "attribute_storage"),
            ("int", "*poly_offset_indices"),
            ("int", "totvert"),
            ("int", "totpoly"),
            ("int", "totloop"),
            ("int", "totcol"),
        ],
    ),
    (
        "Material",
        &[
            ("ID", "id"),
            ("float", "r"),
            ("float", "g"),
            ("float", "b"),
            ("float", "a"),
            ("float", "alpha"),
            ("bNodeTree", "*nodetree"),
        ],
    ),
    (
        "FileGlobal",
        &[("Scene", "*curscene"), ("ViewLayer", "*cur_view_layer")],
    ),
    ("Scene", &[("ID", "id")]),
    ("ViewLayer", &[("ListBase", "object_bases")]),
    (
        "Base",
        &[("Base", "*next"), ("Object", "*object"), ("short", "flag")],
    ),
];

pub(super) const POSITIONS: u64 = 0x47;
pub(super) const NODE: u64 = 0x31;
pub(super) const UNUSED: u64 = 0x99;
pub(super) const TRIANGLE: [f32; 9] = [0., 0., 0., 1., 0., 0., 0., 1., 0.];
pub(super) const IDENTITY: [f32; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

#[derive(Clone, Copy)]
pub(super) struct Placement {
    pub parent: u64,
    pub parent_kind: u16,
    pub parent_inverse: [f32; 16],
    pub location: [f32; 3],
    pub scale: [f32; 3],
    pub turn: f32,
    pub constraint: u64,
    pub rotation_mode: u16,
    pub restrictions: u8,
}

pub(super) const PLAIN: Placement = Placement {
    parent: 0,
    parent_kind: 0,
    parent_inverse: IDENTITY,
    location: [0.; 3],
    scale: [1.; 3],
    turn: 0.,
    constraint: 0,
    rotation_mode: 1,
    restrictions: 0,
};

pub(super) struct Slots<'a> {
    pub storage: u8,
    pub values: &'a [i32],
}

pub(super) struct Project {
    file: Bytes,
    big: bool,
    wide: bool,
}

impl Project {
    pub(super) fn new(big: bool, wide: bool) -> Self {
        Self::versioned(big, if wide { 503 } else { 405 })
    }

    pub(super) fn versioned(big: bool, version: u32) -> Self {
        let wide = version >= 500;
        let mut file = Bytes::new(big, wide);
        let order = if big { 'V' } else { 'v' };
        let header = if wide {
            format!("BLENDER17-01{order}{version:04}")
        } else {
            format!("BLENDER-{order}{version}")
        };
        file.data.extend(header.as_bytes());
        Self { file, big, wide }
    }

    fn record(&self) -> Bytes {
        Bytes::new(self.big, self.wide)
    }

    pub(super) fn object(&mut self, address: u64, name: &str, mesh: u64, placement: Placement) {
        let mut object = self.record();
        object.id(name, 66);
        object.u16(if mesh == 0 { 0 } else { 1 });
        object.u16(placement.parent_kind);
        object.u64(placement.parent);
        object.u64(mesh);
        object.f32s(&placement.location);
        object.f32s(&placement.scale);
        object.f32s(&[0., 0., placement.turn]);
        object.f32s(&placement.parent_inverse);
        object.u64(placement.constraint);
        object.u64(placement.constraint);
        object.u16(placement.rotation_mode);
        object.u8s(&[placement.restrictions]);
        self.file
            .block(b"OB\0\0", address, sidx(STRUCTS, "Object"), 1, &object.data);
    }

    pub(super) fn mesh(&mut self, address: u64, name: &str, material: u64, positions: &[f32]) {
        self.mesh_with(address, name, &[material], positions, 1, None);
    }

    pub(super) fn mesh_with(
        &mut self,
        address: u64,
        name: &str,
        materials: &[u64],
        positions: &[f32],
        faces: i32,
        slots: Option<Slots<'_>>,
    ) {
        let vertices = positions.len() as u32 / 3;
        let attributes = 2 + u32::from(slots.is_some());
        let counts = [vertices, faces as u32, 3 * faces as u32];
        self.mesh_header(address, name, attributes, counts, materials.len() as u32);
        self.file.ptrs(0x41, materials);
        let storage = slots.as_ref().map_or(0, |slots| slots.storage);
        let mut records = self.record();
        for (name, storage, array) in [(0x43, 0, 0x45), (0x44, 0, 0x46), (0x4a, storage, 0x4b)] {
            records.u64(name);
            records.u8s(&[storage]);
            records.u64(array);
        }
        let length = records.data.len() / 3 * attributes as usize;
        let index = sidx(STRUCTS, "Attribute");
        self.file.block(
            b"DATA",
            0x42,
            index,
            attributes.into(),
            &records.data[..length],
        );
        self.file.block(b"DATA", 0x43, 0, 1, b"position\0");
        self.file.block(b"DATA", 0x44, 0, 1, b".corner_vert\0");
        self.array(0x45, POSITIONS, vertices.into());
        self.array(0x46, 0x48, 3 * faces as u64);
        self.file.floats(POSITIONS, positions);
        self.file.ints(0x48, &[0, 1, 2].repeat(faces as usize));
        let offsets: Vec<_> = (0..=faces).map(|face| 3 * face).collect();
        self.file.ints(0x49, &offsets);
        if let Some(Slots { storage, values }) = slots {
            self.file.block(b"DATA", 0x4a, 0, 1, b"material_index\0");
            if storage == 0 {
                self.array(0x4b, 0x4c, values.len() as u64);
            } else {
                let mut single = self.record();
                single.u64(0x4c);
                let index = sidx(STRUCTS, "AttributeSingle");
                self.file.block(b"DATA", 0x4b, index, 1, &single.data);
            }
            self.file.ints(0x4c, values);
        }
    }

    fn array(&mut self, address: u64, data: u64, length: u64) {
        let mut array = self.record();
        array.u64(data);
        array.u64(length);
        let index = sidx(STRUCTS, "AttributeArray");
        self.file.block(b"DATA", address, index, 1, &array.data);
    }

    pub(super) fn mesh_header(
        &mut self,
        address: u64,
        name: &str,
        attributes: u32,
        counts: [u32; 3],
        materials: u32,
    ) {
        let mut mesh = self.record();
        mesh.id(name, 66);
        mesh.u64(0x41);
        mesh.u64(0x42);
        mesh.u32(attributes);
        mesh.u64(0x49);
        for count in counts {
            mesh.u32(count);
        }
        mesh.u32(materials);
        self.file
            .block(b"ME\0\0", address, sidx(STRUCTS, "Mesh"), 1, &mesh.data);
    }

    pub(super) fn current_scene(&mut self, scene: u64, view_layer: u64) {
        let mut global = self.record();
        global.u64(scene);
        global.u64(view_layer);
        let index = sidx(STRUCTS, "FileGlobal");
        self.file.block(b"GLOB", 0x10, index, 1, &global.data);
    }

    pub(super) fn scene(&mut self, address: u64, view_layer: u64, bases: &[(u64, u16, u64)]) {
        let mut scene = self.record();
        scene.id("SCScene", 66);
        self.file
            .block(b"SC\0\0", address, sidx(STRUCTS, "Scene"), 1, &scene.data);
        let mut layer = self.record();
        layer.u64(if bases.is_empty() { 0 } else { 0x61 });
        layer.u64(0);
        let index = sidx(STRUCTS, "ViewLayer");
        self.file.block(b"DATA", view_layer, index, 1, &layer.data);
        for (address, &(object, flag, next)) in (0x61..).zip(bases) {
            let mut base = self.record();
            base.u64(next);
            base.u64(object);
            base.u16(flag);
            let index = sidx(STRUCTS, "Base");
            self.file.block(b"DATA", address, index, 1, &base.data);
        }
    }

    pub(super) fn material(&mut self, address: u64, name: &str, stored: [f32; 3], node: [f32; 3]) {
        let mut material = self.record();
        material.id(name, 66);
        material.f32s(&stored);
        material.f32s(&[1., 0.25]);
        material.u64(0x30);
        let index = sidx(STRUCTS, "Material");
        self.file
            .block(b"MA\0\0", address, index, 1, &material.data);
        let mut tree = self.record();
        tree.u64(NODE);
        tree.u64(NODE);
        let index = sidx(STRUCTS, "bNodeTree");
        self.file.block(b"DATA", 0x30, index, 1, &tree.data);
        let index = sidx(STRUCTS, "bNode");
        self.file
            .shader_node(index, NODE, 0, "ShaderNodeBsdfPrincipled", 0x32);
        self.file.rgba_sock(
            sidx(STRUCTS, "bNodeSocket"),
            sidx(STRUCTS, "bNodeSocketValueRGBA"),
            0x32,
            0x33,
            "Base Color",
            [node[0], node[1], node[2], 1.],
        );
    }

    pub(super) fn floats(&mut self, address: u64, values: &[f32]) {
        self.file.floats(address, values);
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        self.file
            .block(b"DNA1", 2, 0, 1, &catalog(self.big, PRIMS, STRUCTS));
        self.file.block(b"ENDB", 0, 0, 0, &[]);
        self.file.data
    }
}
