use std::collections::BTreeSet;

const ID: &[(&str, &str)] = &[("void", "*lib"), ("char", "name[24]")];
const OBJECT: &[(&str, &str)] = &[
    ("ID", "id"),
    ("int", "type"),
    ("void", "*data"),
    ("Material", "**mat"),
    ("char", "*matbits"),
    ("int", "totcol"),
    ("float", "obmat[4][4]"),
];
const MESH: &[(&str, &str)] = &[
    ("ID", "id"),
    ("Material", "**mat"),
    ("MVert", "*mvert"),
    ("MFace", "*mface"),
    ("int", "totvert"),
    ("int", "totface"),
    ("int", "totcol"),
];
const VERTEX: &[(&str, &str)] = &[("float", "co[3]")];
const FACE: &[(&str, &str)] = &[
    ("int", "v1"),
    ("int", "v2"),
    ("int", "v3"),
    ("int", "v4"),
    ("int", "mat_nr"),
];
const MATERIAL: &[(&str, &str)] = &[
    ("ID", "id"),
    ("float", "r"),
    ("float", "g"),
    ("float", "b"),
    ("float", "alpha"),
];
const TYPES: &[(&str, u16)] = &[
    ("void", 0),
    ("char", 1),
    ("int", 4),
    ("float", 4),
    ("ID", 28),
    ("Object", 112),
    ("Mesh", 52),
    ("MVert", 12),
    ("MFace", 20),
    ("Material", 44),
];
const STRUCTURES: &[(&str, &[(&str, &str)])] = &[
    ("ID", ID),
    ("Object", OBJECT),
    ("Mesh", MESH),
    ("MVert", VERTEX),
    ("MFace", FACE),
    ("Material", MATERIAL),
];

pub(super) fn blend(big: bool) -> Vec<u8> {
    let mut file = Bytes::new(big);
    file.data.extend(if big {
        b"BLENDER_V279"
    } else {
        b"BLENDER_v279"
    });
    let mut object = Bytes::new(big);
    object.id("OBPanel");
    object.numbers(&[1, 10, 14, 15, 2]);
    object.floats(&[
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 5., -2., 4., 1.,
    ]);
    file.block(b"OB\0\0", 1, 1, 1, &object.data);
    let mut mesh = Bytes::new(big);
    mesh.id("MEPanelMesh");
    mesh.numbers(&[11, 12, 13, 4, 2, 2]);
    file.block(b"ME\0\0", 10, 2, 1, &mesh.data);
    let mut slots = Bytes::new(big);
    slots.numbers(&[20, 0]);
    file.block(b"DATA", 11, 0, 1, &slots.data);
    let mut verts = Bytes::new(big);
    verts.floats(&[0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.]);
    file.block(b"DATA", 12, 3, 4, &verts.data);
    let mut faces = Bytes::new(big);
    faces.numbers(&[0, 1, 2, 0, 0, 0, 2, 3, 0, 1]);
    file.block(b"DATA", 13, 4, 2, &faces.data);
    let mut overrides = Bytes::new(big);
    overrides.numbers(&[0, 21]);
    file.block(b"DATA", 14, 0, 1, &overrides.data);
    file.block(b"DATA", 15, 0, 1, &[0, 1, 0, 0]);
    for (address, name, color) in [
        (20, "MARed", [1., 0., 0., 1.]),
        (21, "MABlue", [0., 0., 1., 1.]),
    ] {
        let mut material = Bytes::new(big);
        material.id(name);
        material.floats(&color);
        file.block(b"MA\0\0", address, 5, 1, &material.data);
    }
    file.block(b"DNA1", 2, 0, 1, &catalog(big));
    file.block(b"ENDB", 0, 0, 0, &[]);
    file.data
}

fn catalog(big: bool) -> Vec<u8> {
    let names: Vec<_> = STRUCTURES
        .iter()
        .flat_map(|(_, fields)| fields.iter().map(|(_, f)| *f))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut dna = Bytes::new(big);
    dna.data.extend(b"SDNANAME");
    dna.strings(names.iter().copied());
    dna.data.extend(b"TYPE");
    dna.strings(TYPES.iter().map(|(name, _)| *name));
    dna.data.extend(b"TLEN");
    for &(_, length) in TYPES {
        dna.short(length);
    }
    dna.align();
    dna.data.extend(b"STRC");
    dna.numbers(&[STRUCTURES.len() as u32]);
    let type_id = |lookup| TYPES.iter().position(|&(name, _)| name == lookup).unwrap() as u16;
    for (kind, fields) in STRUCTURES {
        dna.short(type_id(*kind));
        dna.short(fields.len() as u16);
        for (kind, name) in *fields {
            dna.short(type_id(*kind));
            dna.short(names.iter().position(|n| n == name).unwrap() as u16);
        }
    }
    dna.data
}

struct Bytes {
    big: bool,
    data: Vec<u8>,
}

impl Bytes {
    fn new(big: bool) -> Self {
        Self {
            big,
            data: Vec::new(),
        }
    }

    fn numbers(&mut self, numbers: &[u32]) {
        for &n in numbers {
            self.data.extend(if self.big {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            });
        }
    }

    fn short(&mut self, n: u16) {
        self.data.extend(if self.big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        });
    }

    fn floats(&mut self, numbers: &[f32]) {
        for n in numbers {
            self.numbers(&[n.to_bits()]);
        }
    }

    fn align(&mut self) {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
    }

    fn strings<'a>(&mut self, strings: impl ExactSizeIterator<Item = &'a str>) {
        self.numbers(&[strings.len() as u32]);
        for value in strings {
            self.data.extend(value.as_bytes());
            self.data.push(0);
        }
        self.align();
    }

    fn block(&mut self, code: &[u8; 4], address: u32, index: u32, count: u32, body: &[u8]) {
        self.data.extend(code);
        self.numbers(&[body.len() as u32, address, index, count]);
        self.data.extend(body);
    }

    fn id(&mut self, value: &str) {
        self.numbers(&[0]);
        let mut field = [0u8; 24];
        field[..value.len()].copy_from_slice(value.as_bytes());
        self.data.extend(field);
    }
}
