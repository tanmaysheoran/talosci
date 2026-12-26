mod blend_42_fixture;
mod blend_50_fixture;
mod blend_datablocks;
mod blend_datablocks_fixture;
mod blend_left_out;
mod blend_modern;
mod blend_modern_fixture;
mod blend_visibility;
mod design_mesh_fixture;

use serde_json::Value;
use std::{collections::BTreeSet, fs, path::PathBuf};
use talos_core::design_mesh::{blend, cdb};

#[test]
fn synthetic_blend_splits_seams_and_applies_saved_placement() {
    for big in [false, true] {
        let scene = blend::scene(&design_mesh_fixture::blend(big)).unwrap();
        assert_eq!(arr(&scene["objects"]).len(), 2);
        let first = &scene["objects"][0];
        let second = &scene["objects"][1];
        assert_eq!(first["name"], "Panel — Red");
        assert_eq!(first["material"], "Red");
        assert_eq!(first["first_triangle"], 0);
        assert_eq!(first["triangle_count"], 1);
        assert_eq!(second["name"], "Panel — Blue");
        assert_eq!(second["material"], "Blue");
        assert_eq!(second["first_triangle"], 1);
        assert_eq!(second["triangle_count"], 1);
        let indices = indices(&scene);
        assert!(indices[..3]
            .iter()
            .all(|vertex| !indices[3..].contains(vertex)));
        assert_eq!(positions(&scene).len(), 6);
        assert_eq!(colors(&scene)[indices[0]], [1.0, 0.0, 0.0]);
        assert_eq!(colors(&scene)[indices[3]], [0.0, 0.0, 1.0]);
        assert_eq!(positions(&scene)[indices[0]], [5.0, -2.0, 4.0]);
        assert_eq!(positions(&scene)[indices[3]], [5.0, -2.0, 4.0]);
    }
}

#[test]
fn blend_rejects_malformed_and_unsupported_records() {
    let valid = design_mesh_fixture::blend(false);
    let mut bad_version = valid.clone();
    bad_version[9..12].copy_from_slice(b"630");
    assert!(blend::scene(&bad_version)
        .unwrap_err()
        .contains("unsupported Blender 630"));
    let mut oversized = valid.clone();
    oversized[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(blend::scene(&oversized).unwrap_err().contains("truncated"));
    assert!(blend::scene(&valid[..valid.len() - 1]).is_err());
    assert!(blend::scene(b"BLENDER-v279unstructured").is_err());
    let mut bogus = valid.clone();
    bogus.extend_from_slice(b"junk");
    assert!(blend::scene(&bogus).unwrap_err().contains("end block"));
}

fn tetra(kind: u32) -> String {
    use std::fmt::Write;
    let mut text = format!("/UNITS,SI\nET,9,{kind}\nNBLOCK,6,SOLID,10,10\n(3i8,6e16.9)\n");
    let vertices = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0.5, 0., 0.],
        [0.5, 0.5, 0.],
        [0., 0.5, 0.],
        [0., 0., 0.5],
        [0.5, 0., 0.5],
        [0., 0.5, 0.5],
    ];
    for (i, [x, y, z]) in vertices.into_iter().enumerate() {
        writeln!(text, "{:8}{:8}{:8}{x:16.9E}{y:16.9E}{z:16.9E}", i + 1, 0, 0).unwrap();
    }
    text.push_str("      -1\nEBLOCK,19,SOLID,71,1\n(19i8)\n");
    for number in [2, 9, 1, 1, 0, 0, 0, 0, 10, 0, 71, 1, 2, 3, 4, 5, 6, 7, 8] {
        write!(text, "{number:8}").unwrap();
    }
    write!(text, "\n{:8}{:8}\n      -1\nMP,EX,2,2.0D+10\n", 9, 10).unwrap();
    text
}

#[test]
fn cdb_validates_blocks_and_labels_source_geometry() {
    let input = tetra(187);
    let scene = cdb::scene(input.as_bytes()).unwrap();
    assert_eq!(scene["units"], "m");
    assert_eq!(positions(&scene).len(), 4);
    assert_eq!(indices(&scene).len(), 12);
    let element = &scene["objects"][0];
    assert_eq!(element["id"], "element:71");
    assert_eq!(element["properties"]["EX"], 2.0e10);
    assert_eq!(
        element["properties"]["node_ids"],
        "1, 2, 3, 4, 5, 6, 7, 8, 9, 10"
    );
    assert!(has_warning(&scene, "linearized"));
    assert!(cdb::scene(tetra(999).as_bytes())
        .unwrap_err()
        .contains("999"));
    assert!(
        cdb::scene(input.replace("10,10\n(3", "10,11\n(3").as_bytes())
            .unwrap_err()
            .contains("record count")
    );
    assert!(cdb::scene(
        input
            .replace("       9      10\n      -1", "       9      12\n      -1")
            .as_bytes()
    )
    .unwrap_err()
    .contains("absent node"));
    assert!(cdb::scene(
        input
            .replace("       9      10\n      -1", "       9\n      -1")
            .as_bytes()
    )
    .unwrap_err()
    .contains("continuation"));
}

#[test]
fn cdb_material_properties_follow_the_last_definition() {
    let cases = [
        ("MP,EX,2,7.0E10", Some(7.0e10), false),
        ("MP,EX,3,7.0E10", Some(2.0e10), false),
        ("MPDATA,R5.0,1,EX,2,1,3.0E10,", Some(3.0e10), false),
        (
            "MPDATA,R5.0,1,EX,2,1,3.0E10,\nMP,EX,2,7.0E10",
            Some(7.0e10),
            false,
        ),
        ("MPDATA,EX,2,1,3.0E10", Some(3.0e10), false),
        ("MP,EX,2,2.0E10*1.1", None, true),
        ("MP,EX,2", None, true),
        ("MP,EX,2,BASE*1.1\nMP,EX,2,7.0E10", Some(7.0e10), true),
        ("MP,EX,MATID,7.0E10", None, true),
        ("MP,DENS,2,RHO", Some(2.0e10), true),
    ];
    assert_material_cases(&cases);
}

#[test]
fn cdb_material_tables_show_only_the_first_temperature_sample() {
    let cases = [
        ("MPDATA,R5.0,2,EX,2,1,3.0E10,4.0E10", Some(3.0e10), true),
        ("MPDATA,R5.0,1,EX,2,2,4.0E10", Some(2.0e10), true),
        ("MPDATA,EX,2,,4.0E10", Some(2.0e10), true),
        (
            "MPDATA,EX,2,2,4.0E10\nMPDATA,EX,2,1,3.0E10",
            Some(3.0e10),
            true,
        ),
        (
            "MP,EX,2,BASE\nMPDATA,R5.0,1,EX,2,2,4.0E10\nMPDATA,EX,2,,5.0E10",
            None,
            true,
        ),
        ("MPDATA,R5.0,1,EX,2,SLOT,3.0E10", None, true),
        ("MP,EX,2,7.0E10,0,0.0", Some(7.0e10), false),
        ("MP,EX,2,7.0E10,-5.0E6", None, true),
    ];
    assert_material_cases(&cases);
}

fn assert_material_cases(cases: &[(&str, Option<f64>, bool)]) {
    for (commands, expected, warned) in cases {
        let input = format!("{}{commands}\n", tetra(187));
        let scene = cdb::scene(input.as_bytes()).unwrap();
        let properties = &scene["objects"][0]["properties"];
        assert_eq!(
            properties.get("EX").map(|value| value.as_f64().unwrap()),
            *expected,
            "{commands}"
        );
        assert_eq!(has_warning(&scene, "first samples"), *warned, "{commands}");
    }
}

#[test]
#[ignore = "requires the read-only upstream fixture directory in TALOS_SCENE_FIXTURES"]
fn pinned_blender_sdna_legacy_cubes_and_polygon_mesh() {
    let (cubes, oracle) = pinned("4Cubes4Mats_248.blend");
    let scene = blend::scene(&cubes).unwrap();
    let scene_positions = positions(&scene);
    let scene_colors = colors(&scene);
    let ix = indices(&scene);
    assert_eq!(ix.len(), 48 * 3);
    assert_eq!(scene_positions.len(), 32);
    assert_eq!(arr(&scene["objects"]).len(), 4);
    for (ordinal, rendered) in arr(&scene["objects"]).iter().enumerate() {
        let object = &oracle["objects"][ordinal + 1];
        let material = &oracle["materials"][ordinal];
        assert_eq!(rendered["name"], object["object"]);
        assert_eq!(rendered["material"], material["material"]);
        let loc = vector(arr(&object["loc"]));
        let rgb = vector(arr(&material["diffuse_rgb"]));
        let first = rendered["first_triangle"].as_u64().unwrap() as usize * 3;
        assert_eq!(rendered["triangle_count"], 12);
        let vertices: BTreeSet<_> = ix[first..first + 36].iter().copied().collect();
        assert_eq!(vertices.len(), 8);
        for axis in 0..3 {
            let found = vertices.iter().map(|&vertex| scene_positions[vertex][axis]);
            near(
                found.clone().fold(f64::INFINITY, f64::min),
                loc[axis] - 1.,
                0.00001,
            );
            near(
                found.fold(f64::NEG_INFINITY, f64::max),
                loc[axis] + 1.,
                0.00001,
            );
            for &vertex in &vertices {
                near(scene_colors[vertex][axis], rgb[axis], 0.000001);
            }
        }
    }

    let (polygon_file, oracle) = pinned("test_279.blend");
    let scene = blend::scene(&polygon_file).unwrap();
    let mesh = &scene["objects"][0];
    assert_eq!(mesh["triangle_count"], oracle["meshes"][0]["totpoly"]);
    assert_eq!(mesh["material"], oracle["materials"][0]["material"]);
    assert_eq!(positions(&scene).len(), 84);
    assert!(positions(&scene).iter().any(|point| {
        let expected = [-1.58870101, -3.27708169, 4.13900656];
        (0..3).all(|axis| (point[axis] - expected[axis]).abs() < 0.00001)
    }));
    assert!(has_warning(&scene, "Image textures"));

    let (compressed, _) = pinned("BlenderDefault_250_Compressed.blend");
    let scene = blend::scene(&compressed).unwrap();
    assert_eq!(scene["objects"][0]["name"], "Cube");
    assert_eq!(scene["objects"][0]["triangle_count"], 12);
    assert_eq!(positions(&scene).len(), 8);
}

#[test]
#[ignore = "requires the read-only upstream fixture directory in TALOS_SCENE_FIXTURES"]
fn pinned_ansys_cdb_hexbeam_source_metadata_and_exterior() {
    let (bytes, oracle) = pinned("HexBeam.cdb");
    let scene = cdb::scene(&bytes).unwrap();
    assert_eq!(indices(&scene).len(), 176 * 3);
    assert_eq!(positions(&scene).len(), 90);
    let element = &scene["objects"][0];
    let source = &oracle["first_element"];
    assert_eq!(element["properties"]["element_id"], source["element_id"]);
    assert_eq!(
        element["properties"]["element_kind"],
        oracle["element_kind"]
    );
    assert_eq!(element["properties"]["material_id"], source["material_id"]);
    assert_eq!(element["properties"]["type_id"], source["local_type_id"]);
    assert_eq!(
        element["properties"]["archive_node_count"],
        oracle["node_count"]
    );
    assert_eq!(element["properties"]["archive_element_count"], 40);
    let node_list = arr(&source["node_ids"])
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    assert_eq!(element["properties"]["node_ids"], node_list);
    assert_eq!(element["properties"]["EX"], 7.0e10);
    assert_eq!(element["properties"]["NUXY"], 0.35);
    assert_eq!(element["properties"]["DENS"], 2700.0);
    assert!(scene["units"].is_null());
    assert!(has_warning(&scene, "linearized"));
    assert!(has_warning(&scene, "not evaluated"));
}

fn pinned(name: &str) -> (Vec<u8>, Value) {
    let root = PathBuf::from(std::env::var_os("TALOS_SCENE_FIXTURES").unwrap());
    let bytes = fs::read(root.join(name)).unwrap();
    let oracle: Value =
        serde_json::from_slice(&fs::read(root.join("extended-oracles.json")).unwrap()).unwrap();
    (bytes, oracle[name].clone())
}

fn arr(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn indices(scene: &Value) -> Vec<usize> {
    arr(&scene["geometry"]["indices"])
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect()
}

fn vector(xyz: &[Value]) -> [f64; 3] {
    std::array::from_fn(|i| xyz[i].as_f64().unwrap())
}

fn positions(scene: &Value) -> Vec<[f64; 3]> {
    arr(&scene["geometry"]["positions"])
        .chunks_exact(3)
        .map(vector)
        .collect()
}

fn colors(scene: &Value) -> Vec<[f64; 3]> {
    arr(&scene["geometry"]["vertex_colors"])
        .chunks_exact(3)
        .map(vector)
        .collect()
}

fn has_warning(scene: &Value, needle: &str) -> bool {
    arr(&scene["warnings"])
        .iter()
        .any(|warning| warning.as_str().unwrap().contains(needle))
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}
