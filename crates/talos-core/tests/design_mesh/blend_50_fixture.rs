use crate::blend_modern_fixture::{catalog, sidx, Bytes, StructDef};

pub(super) fn blend_50_wide(big: bool) -> Vec<u8> {
    const PRIMS: &[(&str, u16)] = &[
        ("void", 0),
        ("char", 1),
        ("int8_t", 1),
        ("int", 4),
        ("int64_t", 8),
        ("float", 4),
    ];
    const S: &[StructDef<'_>] = &[
        ("ID", &[("void", "*lib"), ("char", "name[258]")]),
        ("AttributeArray", &[("void", "*data"), ("int64_t", "size")]),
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
        ("ListBase", &[("void", "*first"), ("void", "*last")]),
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
                ("int", "type"),
                ("void", "*data"),
                ("Material", "**mat"),
                ("char", "*matbits"),
                ("int", "totcol"),
                ("float", "object_to_world[4][4]"),
            ],
        ),
        (
            "Mesh",
            &[
                ("ID", "id"),
                ("Material", "**mat"),
                ("AttributeStorage", "attribute_storage"),
                ("int", "*face_offset_indices"),
                ("int", "verts_num"),
                ("int", "faces_num"),
                ("int", "corners_num"),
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
                ("bNodeTree", "*nodetree"),
            ],
        ),
    ];
    let mut f = Bytes::new(big, true);
    f.data.extend(if big {
        b"BLENDER17-01V0500"
    } else {
        b"BLENDER17-01v0500"
    });
    let long_name = format!("OB{}", "LongName50".repeat(8));
    f.obj(sidx(S, "Object"), &long_name, 258, 10, [1., 2., 3.]);
    let mut me = Bytes::new(big, true);
    me.id("MEMesh50", 258);
    me.u64(11);
    me.u64(12);
    me.u32(3);
    me.u64(19);
    me.u32(3);
    me.u32(1);
    me.u32(3);
    me.u32(1);
    f.block(b"ME\0\0", 10, sidx(S, "Mesh"), 1, &me.data);
    f.ptrs(11, &[20]);
    let mut attrs = Bytes::new(big, true);
    for (na, aa) in [(13, 16), (14, 17), (15, 18)] {
        attrs.u64(na);
        attrs.u8s(&[0]);
        attrs.u64(aa);
    }
    f.block(b"DATA", 12, sidx(S, "Attribute"), 3, &attrs.data);
    for (na, s) in [
        (13, b"position\0".as_slice()),
        (14, b".corner_vert\0"),
        (15, b"material_index\0"),
    ] {
        f.block(b"DATA", na, 0, 1, s);
    }
    for (aa, da, sz) in [(16, 40, 3), (17, 41, 3), (18, 42, 1)] {
        let mut a = Bytes::new(big, true);
        a.u64(da);
        a.u64(sz);
        f.block(b"DATA", aa, sidx(S, "AttributeArray"), 1, &a.data);
    }
    f.floats(40, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    f.ints(41, &[0, 1, 2]);
    f.ints(42, &[0]);
    f.ints(19, &[0, 3]);
    let mut mat = Bytes::new(big, true);
    mat.id("MANode50", 258);
    mat.f32s(&[0.1, 0.1, 0.1, 1.0]);
    mat.u64(30);
    f.block(b"MA\0\0", 20, sidx(S, "Material"), 1, &mat.data);
    let mut tree = Bytes::new(big, true);
    tree.u64(31);
    tree.u64(31);
    f.block(b"NT\0\0", 30, sidx(S, "bNodeTree"), 1, &tree.data);
    f.shader_node(sidx(S, "bNode"), 31, 0, "ShaderNodeBsdfPrincipled", 32);
    f.rgba_sock(
        sidx(S, "bNodeSocket"),
        sidx(S, "bNodeSocketValueRGBA"),
        32,
        33,
        "Base Color",
        [0.5, 0.5, 0.5, 1.0],
    );
    f.block(b"DNA1", 2, 0, 1, &catalog(big, PRIMS, S));
    f.block(b"ENDB", 0, 0, 0, &[]);
    f.data
}
