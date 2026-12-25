use super::ogs_tests::{face_table, floats, string, words, zeros, BREP, STREAM, WORLD};
use super::test_builders::{build_zip, make_png, M_STORED, M_ZSTD};
use super::{preview_png, scene};

const PACKED: &str = "Asset/OGS.BlobFolder/OGS/DefaultScene/Fusion_mesh_000";
const PACKED_ID: &str = "0000000000000010";

fn packed_header() -> Vec<u8> {
    let mut world = Vec::new();
    string(&mut world, "ARenderList");
    string(&mut world, "GraphicsGlobalVersion");
    words(&mut world, &[1]);
    string(&mut world, "OGSBlobVersion");
    words(&mut world, &[0]);
    string(&mut world, "PhotoBooth");
    words(&mut world, &[0]);
    world
}

fn identity(world: &mut Vec<u8>) -> usize {
    string(world, "TransformAttribute");
    zeros(world, 5);
    let matrix = world.len();
    for i in 0..16 {
        floats(world, &[if i % 5 == 0 { 1.0 } else { 0.0 }]);
    }
    zeros(world, 2);
    string(world, PACKED_ID);
    matrix
}

fn packed_root(world: &mut Vec<u8>) {
    identity(world);
    zeros(world, 28);
    world.push(1);
    string(world, "Instance");
    string(world, "WorldSerializerEndMark");
}

fn packed_design(indices: [u32; 3], upper_x: f64) -> Vec<u8> {
    let mut world = packed_header();
    let mut mesh = Vec::new();
    string(&mut world, "GroupNode");
    string(&mut world, PACKED_ID);
    face_table(&mut world, 2);
    for x in [0.0f64, 2.0] {
        world.push(1);
        string(&mut world, "Face");
        zeros(&mut world, 46);
        world.extend([8, 0, 0, 7, 0, 0, 0]);
        words(&mut world, &[0, mesh.len() as u32, 9, 9, 6, 3, 1, 0]);
        for bound in [x, 0.0, 0.0, x + upper_x, 1.0, 0.0] {
            world.extend(bound.to_le_bytes());
        }
        zeros(&mut world, if x == 0.0 { 37 } else { 77 });
        for p in [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]] {
            floats(&mut mesh, &p.map(|value| value as f32));
            floats(&mut mesh, &[0.0, 0.0, 1.0, 0.0, 0.0]);
        }
        words(&mut mesh, &indices);
    }
    world.push(0);
    string(&mut world, "TextureMappingAttribute");
    world.extend([0, 0, 0, 0, 0, 1]);
    string(&mut world, "FusionAssetName");
    zeros(&mut world, 727);
    string(&mut world, PACKED_ID);
    world.extend([0, 0, 0, 0, 1]);
    zeros(&mut world, 23);
    world.push(1);
    string(&mut world, "Body");
    zeros(&mut world, 43);
    packed_root(&mut world);
    build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_ZSTD),
        (WORLD, &world, M_ZSTD),
        (STREAM, b"auxiliary graphics", M_ZSTD),
        (PACKED, &mesh, M_ZSTD),
        (BREP, b"unsupported ASM", M_ZSTD),
    ])
}

fn assembly(part: &[u8], translated: bool, reference_id: u32, png: &[u8]) -> Vec<u8> {
    let mut world = packed_header();
    string(&mut world, "EIPContextsClientType");
    string(&mut world, "GroupNode");
    string(&mut world, PACKED_ID);
    world.extend([0, 0, 0, 0, 1, 0]);
    words(&mut world, &[4, 7, 3, 16, 0, 0, 1]);
    let matrix = identity(&mut world);
    if translated {
        let x = matrix + 12 * 4;
        world[x..x + 4].copy_from_slice(&1.0f32.to_le_bytes());
    }
    world.extend([1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
    words(&mut world, &[1, 2, 1]);
    string(&mut world, "VisibilityAttribute");
    world.extend([0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 2, 1]);
    zeros(&mut world, 23);
    world.push(1);
    string(&mut world, "Instance");
    packed_root(&mut world);
    let root = build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_STORED),
        (WORLD, &world, M_ZSTD),
        (STREAM, b"auxiliary graphics", M_ZSTD),
        ("Asset/ProteinAssets.BlobParts/material", b"", M_STORED),
        ("Asset/Previews/big.png", png, M_ZSTD),
    ]);
    let description = serde_json::json!({
        "designDescription": {"designGraphs": [{
            "rootIds": [10],
            "designObjects": [
                {"id": 10, "relativePath": "root.f3d",
                 "references": [{"type": "XREF", "ids": [reference_id]}]},
                {"id": 20, "relativePath": "part.f3d", "references": []}
            ]
        }]}
    });
    build_zip(&[
        ("Manifest.json", br#"{"root":"root.f3d"}"#, M_STORED),
        (
            "DesignDescription.json",
            description.to_string().as_bytes(),
            M_STORED,
        ),
        ("root.f3d", &root, M_ZSTD),
        ("part.f3d", part, M_ZSTD),
    ])
}

#[test]
fn packed_faces_emit_local_indices_and_require_matching_bounds() {
    let model = scene(&packed_design([0, 1, 2], 1.0)).unwrap();
    assert_eq!(
        model["objects"][0]["properties"]["source"],
        "fusion_mesh_display_tessellation"
    );
    assert_eq!(
        model["geometry"]["indices"],
        serde_json::json!([0, 1, 2, 3, 4, 5])
    );
    assert_eq!(model["geometry"]["positions"][9], 2.0);
    assert!(scene(&packed_design([0, 1, 3], 1.0))
        .unwrap_err()
        .contains("out-of-range"));
    assert!(scene(&packed_design([0, 1, 2], 0.5))
        .unwrap_err()
        .contains("outside its mesh bounds"));
}

#[test]
fn packed_package_requires_an_identity_occurrence_and_matching_reference() {
    let part = packed_design([0, 1, 2], 1.0);
    let png = make_png([20, 40, 60]);
    let model = scene(&assembly(&part, false, 20, &png)).unwrap();
    assert_eq!(model["objects"][0]["properties"]["design"], "part.f3d");
    let translated = assembly(&part, true, 20, &png);
    assert!(scene(&translated).unwrap_err().contains("non-identity"));
    assert_eq!(preview_png(&translated).unwrap(), png);
    assert!(scene(&assembly(&part, false, 99, &png))
        .unwrap_err()
        .contains("reference graph"));
}
