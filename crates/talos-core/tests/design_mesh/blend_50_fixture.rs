use crate::blend_modern_fixture::{catalog, sidx, Bytes, StructDef};

pub(super) fn blend_50_wide(big: bool) -> Vec<u8> {
    blend_wide(big, 500, None)
}

pub(super) fn blend_53_components() -> Vec<u8> {
    blend_wide(false, 503, Some(ComponentTransform::default()))
}

pub(super) fn blend_53_parented() -> Vec<u8> {
    blend_53_configured(ComponentTransform {
        parent: 99,
        ..ComponentTransform::default()
    })
}

pub(super) fn blend_53_constrained() -> Vec<u8> {
    blend_53_configured(ComponentTransform {
        constraint: 98,
        ..ComponentTransform::default()
    })
}

pub(super) fn blend_53_reflected() -> Vec<u8> {
    blend_53_configured(ComponentTransform {
        scale: [-2.0, 1.0, 1.0],
        ..ComponentTransform::default()
    })
}

pub(super) fn blend_53_unsupported_deltas() -> Vec<Vec<u8>> {
    [
        ComponentTransform {
            dloc: [0.25, 0.0, 0.0],
            ..ComponentTransform::default()
        },
        ComponentTransform {
            drot: [0.0, 0.0, 0.25],
            ..ComponentTransform::default()
        },
        ComponentTransform {
            dsize: [0.25, 0.0, 0.0],
            ..ComponentTransform::default()
        },
        ComponentTransform {
            dscale: [1.25, 1.0, 1.0],
            ..ComponentTransform::default()
        },
        ComponentTransform {
            dquat: [0.0, 0.0, 0.0, 1.0],
            ..ComponentTransform::default()
        },
        ComponentTransform {
            drot_angle: 0.25,
            ..ComponentTransform::default()
        },
    ]
    .into_iter()
    .map(blend_53_configured)
    .collect()
}

fn blend_53_configured(transform: ComponentTransform) -> Vec<u8> {
    blend_wide(false, 503, Some(transform))
}

#[derive(Clone, Copy)]
struct ComponentTransform {
    parent: u64,
    constraint: u64,
    scale: [f32; 3],
    dloc: [f32; 3],
    drot: [f32; 3],
    dsize: [f32; 3],
    dscale: [f32; 3],
    dquat: [f32; 4],
    drot_angle: f32,
}

impl Default for ComponentTransform {
    fn default() -> Self {
        Self {
            parent: 0,
            constraint: 0,
            scale: [2.0, 1.0, 1.0],
            dloc: [0.0; 3],
            drot: [0.0; 3],
            dsize: [0.0; 3],
            dscale: [1.0; 3],
            dquat: [1.0, 0.0, 0.0, 0.0],
            drot_angle: 0.0,
        }
    }
}

fn blend_wide(big: bool, version: u32, components: Option<ComponentTransform>) -> Vec<u8> {
    const PRIMS: &[(&str, u16)] = &[
        ("void", 0),
        ("char", 1),
        ("int8_t", 1),
        ("short", 2),
        ("int", 4),
        ("int64_t", 8),
        ("float", 4),
    ];
    const OBJECT_MATRIX: &[(&str, &str)] = &[
        ("ID", "id"),
        ("int", "type"),
        ("void", "*data"),
        ("Material", "**mat"),
        ("char", "*matbits"),
        ("int", "totcol"),
        ("float", "object_to_world[4][4]"),
    ];
    const OBJECT_COMPONENTS: &[(&str, &str)] = &[
        ("ID", "id"),
        ("short", "type"),
        ("void", "*data"),
        ("Material", "**mat"),
        ("char", "*matbits"),
        ("int", "totcol"),
        ("float", "loc[3]"),
        ("float", "dloc[3]"),
        ("float", "size[3]"),
        ("float", "dsize[3]"),
        ("float", "dscale[3]"),
        ("float", "rot[3]"),
        ("float", "drot[3]"),
        ("float", "dquat[4]"),
        ("float", "drotAngle"),
        ("Object", "*parent"),
        ("ListBase", "constraints"),
        ("short", "rotmode"),
    ];
    let s: &[StructDef<'_>] = &[
        ("ID", &[("void", "*lib"), ("char", "name[258]")]),
        ("ListBase", &[("void", "*first"), ("void", "*last")]),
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
            if components.is_some() {
                OBJECT_COMPONENTS
            } else {
                OBJECT_MATRIX
            },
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
    f.data
        .extend(format!("BLENDER17-01{}{:04}", if big { 'V' } else { 'v' }, version).as_bytes());
    let long_name = format!("OB{}", "LongName50".repeat(8));
    if let Some(transform) = components {
        let mut object = Bytes::new(big, true);
        object.id(&long_name, 258);
        object.u16(1);
        object.u64(10);
        object.u64(11);
        object.u64(0);
        object.u32(1);
        object.f32s(&[1., 2., 3.]);
        object.f32s(&transform.dloc);
        object.f32s(&transform.scale);
        object.f32s(&transform.dsize);
        object.f32s(&transform.dscale);
        object.f32s(&[0., 0., std::f32::consts::FRAC_PI_2]);
        object.f32s(&transform.drot);
        object.f32s(&transform.dquat);
        object.f32s(&[transform.drot_angle]);
        object.u64(transform.parent);
        object.u64(transform.constraint);
        object.u64(0);
        object.u16(1);
        f.block(b"OB\0\0", 1, sidx(s, "Object"), 1, &object.data);
    } else {
        f.obj(sidx(s, "Object"), &long_name, 258, 10, [1., 2., 3.]);
    }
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
    f.block(b"ME\0\0", 10, sidx(s, "Mesh"), 1, &me.data);
    f.ptrs(11, &[20]);
    let mut attrs = Bytes::new(big, true);
    for (na, aa) in [(13, 16), (14, 17), (15, 18)] {
        attrs.u64(na);
        attrs.u8s(&[0]);
        attrs.u64(aa);
    }
    f.block(b"DATA", 12, sidx(s, "Attribute"), 3, &attrs.data);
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
        f.block(b"DATA", aa, sidx(s, "AttributeArray"), 1, &a.data);
    }
    f.floats(40, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    f.ints(41, &[0, 1, 2]);
    f.ints(42, &[0]);
    f.ints(19, &[0, 3]);
    let mut mat = Bytes::new(big, true);
    mat.id("MANode50", 258);
    mat.f32s(&[0.1, 0.1, 0.1, 1.0]);
    mat.u64(30);
    f.block(b"MA\0\0", 20, sidx(s, "Material"), 1, &mat.data);
    let mut tree = Bytes::new(big, true);
    tree.u64(31);
    tree.u64(31);
    f.block(b"NT\0\0", 30, sidx(s, "bNodeTree"), 1, &tree.data);
    f.shader_node(sidx(s, "bNode"), 31, 0, "ShaderNodeBsdfPrincipled", 32);
    f.rgba_sock(
        sidx(s, "bNodeSocket"),
        sidx(s, "bNodeSocketValueRGBA"),
        32,
        33,
        "Base Color",
        [0.5, 0.5, 0.5, 1.0],
    );
    f.block(b"DNA1", 2, 0, 1, &catalog(big, PRIMS, s));
    f.block(b"ENDB", 0, 0, 0, &[]);
    f.data
}
