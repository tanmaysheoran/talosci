use crate::blend_modern_fixture::{catalog, sidx, Bytes, StructDef};

pub(super) fn blend_42_modern() -> Vec<u8> {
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
                ("CustomData", "vdata"),
                ("CustomData", "ldata"),
                ("CustomData", "pdata"),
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
                ("char", "use_nodes"),
                ("bNodeTree", "*nodetree"),
            ],
        ),
    ];
    let mut f = Bytes::new(false, false);
    f.data.extend(b"BLENDER-v402");
    f.obj(sidx(S, "Object"), "OBPanel42", 66, 10, [10., 0., -5.]);
    let mut me = Bytes::new(false, false);
    me.id("MEMesh42", 66);
    me.u64(11);
    me.u64(12);
    me.u32(1);
    me.u64(14);
    me.u32(1);
    me.u64(16);
    me.u32(1);
    me.u64(18);
    me.u32(4);
    me.u32(4);
    me.u32(140);
    me.u32(2);
    f.block(b"ME\0\0", 10, sidx(S, "Mesh"), 1, &me.data);
    f.ptrs(11, &[20, 21]);
    let li = sidx(S, "CustomDataLayer");
    f.layer(li, 12, 13, 48, "position");
    f.layer(li, 14, 15, 11, ".corner_vert");
    f.layer(li, 16, 17, 11, "material_index");
    f.floats(13, &[0., 0., 0., 3., 0., 0., 3., 3., 0., 0., 2., 0.]);
    let mut cv = vec![0, 1, 2, 0, 2, 3, 0, 2, 1, 3];
    cv.resize(140, 0);
    f.ints(15, &cv);
    f.ints(17, &[0, 1, 0, 0]);
    f.ints(18, &[0, 3, 6, 10, 140]);
    let mut m0 = Bytes::new(false, false);
    m0.id("MAPrincipled", 66);
    m0.f32s(&[0.9, 0.9, 0.9, 1.0]);
    m0.u8s(&[1]);
    m0.u64(30);
    f.block(b"MA\0\0", 20, sidx(S, "Material"), 1, &m0.data);
    let mut m1 = Bytes::new(false, false);
    m1.id("MAFallback", 66);
    m1.f32s(&[0.2, 0.4, 0.8, 0.5]);
    m1.u8s(&[0]);
    m1.u64(0);
    f.block(b"MA\0\0", 21, sidx(S, "Material"), 1, &m1.data);
    let mut tree = Bytes::new(false, false);
    tree.u64(31);
    tree.u64(32);
    f.block(b"DATA", 30, sidx(S, "bNodeTree"), 1, &tree.data);
    let (ni, si, ri) = (
        sidx(S, "bNode"),
        sidx(S, "bNodeSocket"),
        sidx(S, "bNodeSocketValueRGBA"),
    );
    f.shader_node(ni, 31, 32, "ShaderNodeEmission", 33);
    f.shader_node(ni, 32, 0, "ShaderNodeBsdfPrincipled", 34);
    f.rgba_sock(si, ri, 33, 35, "Color", [0., 1., 0., 1.]);
    f.rgba_sock(si, ri, 34, 36, "Base Color", [0.214_041_14, 0.05, 0.5, 1.0]);
    f.block(b"DNA1", 2, 0, 1, &catalog(false, PRIMS, S));
    f.block(b"ENDB", 0, 0, 0, &[]);
    f.data
}
