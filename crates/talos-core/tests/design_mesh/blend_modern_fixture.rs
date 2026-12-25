use std::collections::{BTreeSet, HashMap};

pub(super) type StructDef<'a> = (&'a str, &'a [(&'a str, &'a str)]);

pub(super) struct Bytes {
    pub(super) big: bool,
    pub(super) wide: bool,
    pub(super) data: Vec<u8>,
}

impl Bytes {
    pub(super) fn new(big: bool, wide: bool) -> Self {
        Self {
            big,
            wide,
            data: Vec::new(),
        }
    }

    pub(super) fn u8s(&mut self, values: &[u8]) {
        self.data.extend(values);
    }

    fn emit(&mut self, le: &[u8]) {
        if self.big {
            self.data.extend(le.iter().rev());
        } else {
            self.data.extend(le);
        }
    }

    pub(super) fn u16(&mut self, v: u16) {
        self.emit(&v.to_le_bytes());
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.emit(&v.to_le_bytes());
    }

    pub(super) fn u64(&mut self, v: u64) {
        self.emit(&v.to_le_bytes());
    }

    pub(super) fn i32s(&mut self, values: &[i32]) {
        for &v in values {
            self.u32(v as u32);
        }
    }

    pub(super) fn f32s(&mut self, values: &[f32]) {
        for &v in values {
            self.u32(v.to_bits());
        }
    }

    pub(super) fn fixed(&mut self, text: &str, len: usize) {
        let mut buf = vec![0u8; len];
        let copy = text.len().min(len - 1);
        buf[..copy].copy_from_slice(&text.as_bytes()[..copy]);
        self.data.extend(buf);
    }

    pub(super) fn id(&mut self, name: &str, name_len: usize) {
        self.u64(0);
        self.fixed(name, name_len);
    }

    fn align(&mut self) {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
    }

    fn strings<'a>(&mut self, items: impl ExactSizeIterator<Item = &'a str>) {
        self.u32(items.len() as u32);
        for item in items {
            self.data.extend(item.as_bytes());
            self.data.push(0);
        }
        self.align();
    }

    pub(super) fn block(
        &mut self,
        code: &[u8; 4],
        address: u64,
        index: u32,
        count: u64,
        body: &[u8],
    ) {
        self.data.extend(code);
        if self.wide {
            self.u32(index);
            self.u64(address);
            self.u64(body.len() as u64);
            self.u64(count);
        } else {
            self.u32(body.len() as u32);
            self.u64(address);
            self.u32(index);
            self.u32(count as u32);
        }
        self.data.extend(body);
    }

    pub(super) fn obj(&mut self, idx: u32, id_name: &str, id_len: usize, mesh: u64, t: [f32; 3]) {
        let mut ob = Self::new(self.big, self.wide);
        ob.id(id_name, id_len);
        ob.u32(1);
        ob.u64(mesh);
        ob.u64(0);
        ob.u64(0);
        ob.u32(0);
        ob.f32s(&[
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., t[0], t[1], t[2], 1.,
        ]);
        self.block(b"OB\0\0", 1, idx, 1, &ob.data);
    }

    pub(super) fn shader_node(
        &mut self,
        node_idx: u32,
        addr: u64,
        next: u64,
        idname: &str,
        sock: u64,
    ) {
        let mut node = Self::new(self.big, self.wide);
        node.u64(next);
        node.fixed(idname, 64);
        node.u64(sock);
        node.u64(sock);
        self.block(b"DATA", addr, node_idx, 1, &node.data);
    }

    pub(super) fn rgba_sock(
        &mut self,
        sock_idx: u32,
        rgba_idx: u32,
        addr: u64,
        val_addr: u64,
        label: &str,
        rgba: [f32; 4],
    ) {
        let mut sock = Self::new(self.big, self.wide);
        sock.u64(0);
        sock.fixed(label, 64);
        sock.fixed(label, 64);
        sock.u64(val_addr);
        self.block(b"DATA", addr, sock_idx, 1, &sock.data);
        let mut val = Self::new(self.big, self.wide);
        val.f32s(&rgba);
        self.block(b"DATA", val_addr, rgba_idx, 1, &val.data);
    }

    pub(super) fn layer(&mut self, idx: u32, addr: u64, data_addr: u64, ty: u32, name: &str) {
        let mut l = Self::new(self.big, self.wide);
        l.u32(ty);
        l.fixed(name, 64);
        l.u64(data_addr);
        self.block(b"DATA", addr, idx, 1, &l.data);
    }

    pub(super) fn ints(&mut self, addr: u64, values: &[i32]) {
        let mut b = Self::new(self.big, self.wide);
        b.i32s(values);
        self.block(b"DATA", addr, 0, 1, &b.data);
    }

    pub(super) fn floats(&mut self, addr: u64, values: &[f32]) {
        let mut b = Self::new(self.big, self.wide);
        b.f32s(values);
        self.block(b"DATA", addr, 0, 1, &b.data);
    }

    pub(super) fn ptrs(&mut self, addr: u64, values: &[u64]) {
        let mut b = Self::new(self.big, self.wide);
        for &v in values {
            b.u64(v);
        }
        self.block(b"DATA", addr, 0, 1, &b.data);
    }
}

fn declarator_count(raw: &str) -> (usize, bool) {
    let ptr = raw.starts_with(['*', '(']);
    let raw = raw.trim_start_matches(['*', '(']);
    let (_, suffix) = raw.split_at(raw.find(['[', ')']).unwrap_or(raw.len()));
    let mut n = 1usize;
    for dim in suffix.split('[').skip(1) {
        n *= dim.strip_suffix(']').unwrap().parse::<usize>().unwrap();
    }
    (n, ptr)
}

pub(super) fn catalog(big: bool, prims: &[(&str, u16)], structs: &[StructDef<'_>]) -> Vec<u8> {
    let mut lens: HashMap<&str, u16> = prims.iter().copied().collect();
    for (name, fields) in structs {
        let size: usize = fields
            .iter()
            .map(|(ty, decl)| {
                let (n, ptr) = declarator_count(decl);
                let w = if ptr { 8 } else { lens[ty] as usize };
                w * n
            })
            .sum();
        lens.insert(name, size as u16);
    }
    let types: Vec<_> = prims
        .iter()
        .map(|&(n, _)| (n, lens[n]))
        .chain(structs.iter().map(|&(n, _)| (n, lens[n])))
        .collect();
    let names: Vec<_> = structs
        .iter()
        .flat_map(|(_, fields)| fields.iter().map(|(_, n)| *n))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut dna = Bytes::new(big, false);
    dna.data.extend(b"SDNANAME");
    dna.strings(names.iter().copied());
    dna.data.extend(b"TYPE");
    dna.strings(types.iter().map(|(n, _)| *n));
    dna.data.extend(b"TLEN");
    for &(_, len) in &types {
        dna.u16(len);
    }
    dna.align();
    dna.data.extend(b"STRC");
    dna.u32(structs.len() as u32);
    let tid = |k: &str| types.iter().position(|&(n, _)| n == k).unwrap() as u16;
    for (name, fields) in structs {
        dna.u16(tid(name));
        dna.u16(fields.len() as u16);
        for (ty, field) in *fields {
            dna.u16(tid(ty));
            dna.u16(names.iter().position(|n| n == field).unwrap() as u16);
        }
    }
    dna.data
}

pub(super) fn sidx(structs: &[StructDef<'_>], name: &str) -> u32 {
    structs.iter().position(|&(n, _)| n == name).unwrap() as u32
}

fn skippable_zstd(chunks: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in chunks {
        out.extend(zstd::encode_all(*chunk, 3).unwrap());
    }
    let meta = b"seek";
    out.extend(0x184D_2A5Eu32.to_le_bytes());
    out.extend((meta.len() as u32).to_le_bytes());
    out.extend(meta);
    out
}

pub(super) fn blend_35_zstd() -> Vec<u8> {
    const PRIMS: &[(&str, u16)] = &[("void", 0), ("char", 1), ("int", 4), ("float", 4)];
    const S: &[StructDef<'_>] = &[
        ("ID", &[("void", "*lib"), ("char", "name[66]")]),
        (
            "CustomDataLayer",
            &[("int", "type"), ("char", "name[64]"), ("void", "*data")],
        ),
        (
            "CustomData",
            &[("CustomDataLayer", "*layers"), ("int", "totlayer")],
        ),
        (
            "MPoly",
            &[("int", "loopstart"), ("int", "totloop"), ("int", "mat_nr")],
        ),
        ("MLoop", &[("int", "v")]),
        (
            "Object",
            &[
                ("ID", "id"),
                ("int", "type"),
                ("void", "*data"),
                ("Material", "**mat"),
                ("char", "*matbits"),
                ("int", "totcol"),
                ("float", "obmat[4][4]"),
            ],
        ),
        (
            "Mesh",
            &[
                ("ID", "id"),
                ("Material", "**mat"),
                ("CustomData", "vdata"),
                ("MPoly", "*mpoly"),
                ("MLoop", "*mloop"),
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
                ("char", "use_nodes"),
            ],
        ),
    ];
    let mut f = Bytes::new(false, false);
    f.data.extend(b"BLENDER-v305");
    f.obj(sidx(S, "Object"), "OBModern35", 66, 10, [2., 3., -1.]);
    let mut me = Bytes::new(false, false);
    me.id("MEMesh35", 66);
    me.u64(11);
    me.u64(12);
    me.u32(1);
    me.u64(14);
    me.u64(15);
    me.u32(4);
    me.u32(2);
    me.u32(7);
    me.u32(1);
    f.block(b"ME\0\0", 10, sidx(S, "Mesh"), 1, &me.data);
    f.ptrs(11, &[20]);
    f.layer(sidx(S, "CustomDataLayer"), 12, 13, 48, "position");
    f.floats(13, &[0., 0., 0., 2., 0., 0., 2., 2., 0., 0., 2., 0.]);
    let mut polys = Bytes::new(false, false);
    polys.i32s(&[0, 4, 0, 4, 3, 0]);
    f.block(b"DATA", 14, sidx(S, "MPoly"), 2, &polys.data);
    let mut loops = Bytes::new(false, false);
    loops.i32s(&[0, 1, 2, 3, 0, 0, 1]);
    f.block(b"DATA", 15, sidx(S, "MLoop"), 7, &loops.data);
    let mut mat = Bytes::new(false, false);
    mat.id("MAMat35", 66);
    mat.f32s(&[0.25, 0.5, 0.75, 1.0]);
    mat.u8s(&[0]);
    f.block(b"MA\0\0", 20, sidx(S, "Material"), 1, &mat.data);
    f.block(b"DNA1", 2, 0, 1, &catalog(false, PRIMS, S));
    f.block(b"ENDB", 0, 0, 0, &[]);
    let mid = f.data.len() / 2;
    skippable_zstd(&[&f.data[..mid], &f.data[mid..]])
}
