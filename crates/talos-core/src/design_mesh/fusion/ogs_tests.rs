use super::test_builders::{build_box_sab, build_zip, make_png, M_STORED, M_ZSTD};
use super::{preview_png, scene};

pub(super) const WORLD: &str = "Asset/OGS.BlobFolder/OGS/DefaultScene/world";
pub(super) const STREAM: &str = "Asset/OGS.BlobFolder/OGS/DefaultScene/stream_mesh_000";
pub(super) const BREP: &str = "Asset/Breps.BlobParts/Body.smb";

pub(super) fn string(data: &mut Vec<u8>, text: &str) {
    words(data, &[text.len() as u32]);
    data.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
}

pub(super) fn words(data: &mut Vec<u8>, values: &[u32]) {
    data.extend(values.iter().flat_map(|value| value.to_le_bytes()));
}

pub(super) fn floats(data: &mut Vec<u8>, values: &[f32]) {
    data.extend(values.iter().flat_map(|value| value.to_le_bytes()));
}

pub(super) fn zeros(data: &mut Vec<u8>, len: usize) {
    data.resize(data.len() + len, 0);
}

pub(super) fn face_table(world: &mut Vec<u8>, count: u32) {
    world.push(1);
    string(world, "Faces");
    zeros(world, 29);
    words(world, &[3, 0, 0x00800000, 16, count]);
    zeros(world, 36);
}

fn face(world: &mut Vec<u8>, stored: bool) {
    world.push(1);
    string(world, "Face");
    zeros(world, 46);
    world.push(if stored { 8 } else { 0 });
    zeros(world, if stored { 6 } else { 2 });
    if stored {
        world.push(1);
    } else {
        zeros(world, 77);
    }
}

fn fixture() -> (Vec<u8>, Vec<u8>, usize) {
    let mut world = Vec::new();
    string(&mut world, "ARenderList");
    string(&mut world, "GraphicsGlobalVersion");
    words(&mut world, &[1]);
    string(&mut world, "OGSBlobVersion");
    words(&mut world, &[0]);
    string(&mut world, "RiverRubicon");
    words(&mut world, &[0]);
    let mut mesh = Vec::new();
    let mut invalid_offset = 0;
    for (body_id, origin) in [("0x10", 0.), ("0x20", 2.), ("0x30", 99.)] {
        let hidden = origin == 99.;
        let stream_offset = mesh.len() as u32;
        let first_use = origin == 0.;
        string(&mut world, "GroupNode");
        string(&mut world, body_id);
        face_table(&mut world, 1);
        face(&mut world, !hidden);
        if !hidden {
            string(&mut world, "OgsSimpleMesh");
            floats(&mut world, &[origin, 0., 0., origin + 1., 1., 0.]);
            words(&mut world, &[4]);
            world.extend([1, 0, 1]);
            string(&mut world, "VertexFormat");
            string(&mut world, "0x40");
            if first_use {
                words(&mut world, &[3]);
                for descriptor in [[2, 0, 0], [2, 1, 3], [1, 2, 6]] {
                    words(&mut world, &descriptor);
                    zeros(&mut world, 12);
                }
            }
            words(&mut world, &[1, 0]);
            invalid_offset = world.len();
            words(&mut world, &[stream_offset, 96]);
            world.push(1);
            string(&mut world, "AIndexBuffer");
            string(&mut world, if first_use { "0x50" } else { "0x60" });
            world.push(0);
            words(&mut world, &[0, stream_offset + 96, 12]);
            zeros(&mut world, 130);
            for point in [[origin, 0., 0.], [origin + 1., 0., 0.], [origin, 1., 0.]] {
                floats(&mut mesh, &point);
                floats(&mut mesh, &[0., 0., 1., 0., 0.]);
            }
            words(&mut mesh, &[0, 1, 2]);
        }
        world.push(0);
        if hidden {
            string(&mut world, "VisibilityAttribute");
            world.extend([15, 0, 0, 0, 1, 0]);
        }
        string(&mut world, "TextureMappingAttribute");
        world.extend([0, 0, 0, 0, 0, 1]);
        string(&mut world, "FusionAssetName");
        zeros(&mut world, 727);
        string(&mut world, body_id);
        if hidden {
            world.extend([0, 0, 0, 0, 1]);
        } else {
            world.extend([1, 0, 0, 0, 1]);
            words(&mut world, &[32]);
            zeros(&mut world, 8);
            words(&mut world, &[1]);
            string(&mut world, "FProteinEffectAttribute");
            world.extend([2, 0, 0, 0, 1]);
            string(&mut world, "00000000-0000-0000-0000-000000000000");
            words(&mut world, &[1, 16]);
            world.push(1);
        }
        zeros(&mut world, 23);
        world.push(1);
        string(&mut world, "Body");
        zeros(&mut world, 43);
    }
    string(&mut world, "TransformAttribute");
    zeros(&mut world, 5);
    for index in 0..16 {
        floats(&mut world, &[if index % 5 == 0 { 1. } else { 0. }]);
    }
    zeros(&mut world, 2);
    string(&mut world, "0x70");
    zeros(&mut world, 28);
    world.push(1);
    string(&mut world, "Instance");
    string(&mut world, "WorldSerializerEndMark");
    (world, mesh, invalid_offset)
}

fn f3d(world: &[u8], mesh: &[u8], brep: &[u8], png: &[u8]) -> Vec<u8> {
    build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_ZSTD),
        (WORLD, world, M_ZSTD),
        (STREAM, mesh, M_ZSTD),
        (BREP, brep, M_ZSTD),
        ("Asset/Previews/big.png", png, M_ZSTD),
    ])
}

#[test]
fn zstd_cache_supplies_visible_body_triangles_and_ignores_brep_history() {
    let (world, mesh, _) = fixture();
    let archive = f3d(
        &world,
        &mesh,
        b"unsupported ASM variant",
        &make_png([1, 2, 3]),
    );
    let model = scene(&archive).unwrap();
    assert_eq!(model["units"], "cm");
    assert_eq!(model["up_axis"], "z");
    assert_eq!(model["objects"].as_array().unwrap().len(), 2);
    assert_eq!(
        model["objects"][0]["properties"]["source"],
        "ogs_display_tessellation"
    );
    assert_eq!(model["objects"][1]["first_triangle"], 1);
    assert_eq!(
        model["geometry"]["indices"],
        serde_json::json!([0, 1, 2, 3, 4, 5])
    );
    assert_eq!(model["geometry"]["positions"][9], 2.0);

    let package = build_zip(&[
        ("parts/first.f3d", &archive, M_ZSTD),
        ("parts/second.f3d", &archive, M_STORED),
    ]);
    let packaged = scene(&package).unwrap();
    let objects = packaged["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 4);
    assert_ne!(objects[0]["id"], objects[2]["id"]);
    assert_eq!(objects[2]["properties"]["design"], "parts/second.f3d");
}

#[test]
fn bad_cache_offsets_indices_or_variants_never_publish_partial_geometry() {
    let (mut world, mut mesh, offset) = fixture();
    let png = make_png([20, 40, 60]);
    let broken_offset = u32::MAX.to_le_bytes();
    world[offset..offset + 4].copy_from_slice(&broken_offset);
    let archive = f3d(&world, &mesh, b"unsupported ASM", &png);
    assert!(scene(&archive).unwrap_err().starts_with("no_3d_geometry:"));
    assert_eq!(preview_png(&archive).unwrap(), png);

    let index_start = mesh.len() - 4;
    mesh[index_start..].copy_from_slice(&3u32.to_le_bytes());
    let (mut world, _, _) = fixture();
    assert!(scene(&f3d(&world, &mesh, b"unsupported ASM", &png))
        .unwrap_err()
        .contains("out-of-range Fusion OGS triangle index"));

    world.truncate(world.len() / 2);
    let fallback = scene(&f3d(&world, &mesh, &build_box_sab(4, 0.0), &png)).unwrap();
    assert_eq!(fallback["objects"][0]["properties"]["source"], "asm_brep");
    assert_eq!(fallback["objects"][0]["triangle_count"], 12);
}

fn protein_blob(schema: &str, id: &str, color: [f64; 4]) -> Vec<u8> {
    let mut record = vec![0x80, 0, 1, 0];
    for value in [
        schema,
        id,
        "Appearance",
        "00112233-4455-6677-8899-AABBCCDDEEFF",
    ] {
        words(&mut record, &[value.len() as u32]);
        record.extend_from_slice(value.as_bytes());
    }
    let (prefix, slot, suffix) = if schema == "GenericSchema" {
        (*b"\0\0\0\0\xf0\x3f\0", 120, *b"\0\x02\0\0")
    } else {
        (*b"\x80\0\0\0\0\0\0", 16, *b"\0\x01\0\0")
    };
    zeros(&mut record, slot - prefix.len());
    record.extend(prefix);
    for component in color {
        record.extend(component.to_le_bytes());
    }
    record.extend(suffix);
    build_zip(&[("Library/AssetData/InstanceProperties.bin", &record, M_ZSTD)])
}

#[test]
fn body_material_references_resolve_only_valid_protein_colors_in_the_same_asset() {
    let (world, mesh, _) = fixture();
    let with_material = |path, blob: &[u8]| {
        build_zip(&[
            ("Manifest.dat", b"FusionDocType", M_STORED),
            (WORLD, &world, M_ZSTD),
            (STREAM, &mesh, M_ZSTD),
            (path, blob, M_ZSTD),
        ])
    };
    let path = "Asset/ProteinAssets.BlobParts/ProteinAsset.library.protein";
    let id = "00000000-0000-0000-0000-000000000000";
    for (schema, reference) in [
        ("GenericSchema", id.to_owned()),
        ("PrismOpaqueSchema", format!("{id}_Post2015")),
    ] {
        let rgb = [0.125, 0.25, 0.75, 1.0];
        let valid = protein_blob(schema, &reference, rgb);
        let expected = [rgb[0], rgb[1], rgb[2]].repeat(6);
        let colored = scene(&with_material(path, &valid)).unwrap();
        assert_eq!(
            colored["geometry"]["vertex_colors"],
            serde_json::json!(expected)
        );
        let invalid = protein_blob(schema, &reference, [f64::NAN, 0.25, 0.75, 1.0]);
        for (location, malformed) in [
            (path, invalid.as_slice()),
            (path, &valid[..20]),
            (
                "Other/ProteinAssets.BlobParts/ProteinAsset.library.protein",
                valid.as_slice(),
            ),
        ] {
            let uncolored = scene(&with_material(location, malformed)).unwrap();
            assert!(uncolored["geometry"].get("vertex_colors").is_none());
            assert_eq!(
                uncolored["geometry"]["positions"],
                colored["geometry"]["positions"]
            );
            assert_eq!(
                uncolored["geometry"]["indices"],
                colored["geometry"]["indices"]
            );
        }
    }
}
