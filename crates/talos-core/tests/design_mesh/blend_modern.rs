use crate::{blend_42_fixture, blend_50_fixture, blend_modern_fixture};
use serde_json::Value;
use talos_core::design_mesh::blend;

fn srgb(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn near(actual: f64, expected: f64, tol: f64) {
    assert!((actual - expected).abs() <= tol, "{actual} != {expected}");
}

fn has_warning(scene: &Value, needle: &str) -> bool {
    scene["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains(needle))
}

#[test]
fn zstd_blender_35_reads_custom_data_position_and_skips_degenerate_faces() {
    let bytes = blend_modern_fixture::blend_35_zstd();
    let scene = blend::scene(&bytes).unwrap();
    assert_eq!(scene["up_axis"], "z");
    assert_eq!(scene["objects"].as_array().unwrap().len(), 1);
    let obj = &scene["objects"][0];
    assert_eq!(obj["name"], "Modern35");
    assert_eq!(obj["material"], "Mat35");
    assert_eq!(obj["triangle_count"], 2);
    assert_eq!(obj["properties"]["blender_version"], 305);
    assert_eq!(obj["properties"]["world_x"], 2.0);
    assert_eq!(obj["properties"]["world_y"], 3.0);
    assert_eq!(obj["properties"]["world_z"], -1.0);
    let pos: Vec<_> = scene["geometry"]["positions"]
        .as_array()
        .unwrap()
        .chunks_exact(3)
        .map(|c| {
            [
                c[0].as_f64().unwrap(),
                c[1].as_f64().unwrap(),
                c[2].as_f64().unwrap(),
            ]
        })
        .collect();
    assert_eq!(pos.len(), 4);
    assert!(pos.contains(&[4.0, 5.0, -1.0]));
    assert!(has_warning(&scene, "skipped"));
}

#[test]
fn blender_42_reads_offsets_attributes_world_matrix_and_principled_bsdf() {
    let bytes = blend_42_fixture::blend_42_modern();
    let scene = blend::scene(&bytes).unwrap();
    assert_eq!(scene["up_axis"], "z");
    let objects = scene["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0]["name"], "Panel42 — Principled");
    assert_eq!(objects[0]["material"], "Principled");
    assert_eq!(objects[0]["triangle_count"], 1);
    assert_eq!(objects[1]["name"], "Panel42 — Fallback");
    assert_eq!(objects[1]["material"], "Fallback");
    assert_eq!(objects[1]["triangle_count"], 1);
    let indices: Vec<_> = scene["geometry"]["indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect();
    let colors: Vec<_> = scene["geometry"]["vertex_colors"]
        .as_array()
        .unwrap()
        .chunks_exact(3)
        .map(|c| {
            [
                c[0].as_f64().unwrap(),
                c[1].as_f64().unwrap(),
                c[2].as_f64().unwrap(),
            ]
        })
        .collect();
    near(colors[indices[0]][0], srgb(0.214_041_14), 1e-5);
    near(colors[indices[0]][1], srgb(0.05), 1e-5);
    near(colors[indices[0]][2], srgb(0.5), 1e-5);
    near(colors[indices[3]][0], 0.2, 1e-5);
    near(colors[indices[3]][1], 0.4, 1e-5);
    near(colors[indices[3]][2], 0.8, 1e-5);
    assert_eq!(objects[0]["properties"]["world_x"], 10.0);
    assert_eq!(objects[0]["properties"]["world_z"], -5.0);
    assert!(has_warning(&scene, "Oversized"));
    assert!(has_warning(&scene, "skipped"));
    assert!(has_warning(&scene, "transparency"));
}

#[test]
fn blender_50_wide_header_reads_attribute_storage_and_nodetree_block() {
    for big in [false, true] {
        let bytes = blend_50_fixture::blend_50_wide(big);
        let scene = blend::scene(&bytes).unwrap();
        assert_eq!(scene["up_axis"], "z");
        let obj = &scene["objects"][0];
        assert_eq!(obj["name"], "LongName50".repeat(8));
        assert_eq!(obj["material"], "Node50");
        assert_eq!(obj["triangle_count"], 1);
        assert_eq!(obj["properties"]["blender_version"], 500);
        assert_eq!(obj["properties"]["world_x"], 1.0);
        assert_eq!(obj["properties"]["world_y"], 2.0);
        assert_eq!(obj["properties"]["world_z"], 3.0);
        let colors: Vec<_> = scene["geometry"]["vertex_colors"]
            .as_array()
            .unwrap()
            .chunks_exact(3)
            .map(|c| c[0].as_f64().unwrap())
            .collect();
        near(colors[0], srgb(0.5), 1e-5);
    }
    let bad_wide = b"BLENDER17-01v0600ENDB";
    assert!(blend::scene(bad_wide)
        .unwrap_err()
        .contains("unsupported Blender 600"));
}

#[test]
fn blender_53_uses_saved_root_object_components_when_world_matrix_is_absent() {
    let scene = blend::scene(&blend_50_fixture::blend_53_components()).unwrap();
    assert_eq!(scene["up_axis"], "z");
    let object = &scene["objects"][0];
    assert_eq!(object["properties"]["blender_version"], 503);
    assert_eq!(object["properties"]["world_x"], 1.0);
    assert_eq!(object["properties"]["world_y"], 2.0);
    assert_eq!(object["properties"]["world_z"], 3.0);
    assert_eq!(object["triangle_count"], 1);
    let positions: Vec<_> = scene["geometry"]["positions"]
        .as_array()
        .unwrap()
        .chunks_exact(3)
        .map(|xyz| {
            [
                xyz[0].as_f64().unwrap(),
                xyz[1].as_f64().unwrap(),
                xyz[2].as_f64().unwrap(),
            ]
        })
        .collect();
    assert_eq!(positions.len(), 3);
    for (actual, expected) in
        positions
            .iter()
            .zip([[1.0, 2.0, 3.0], [1.0, 4.0, 3.0], [0.0, 2.0, 3.0]])
    {
        for (&actual, expected) in actual.iter().zip(expected) {
            near(actual, expected, 1e-6);
        }
    }
}

#[test]
fn blender_53_rejects_unresolved_parenting_and_constraints() {
    for (bytes, reason) in [
        (blend_50_fixture::blend_53_parented(), "parented objects"),
        (
            blend_50_fixture::blend_53_constrained(),
            "constrained objects",
        ),
    ] {
        assert!(blend::scene(&bytes).unwrap_err().contains(reason));
    }
}

#[test]
fn blender_53_rejects_non_identity_delta_transforms() {
    for bytes in blend_50_fixture::blend_53_unsupported_deltas() {
        assert!(blend::scene(&bytes)
            .unwrap_err()
            .contains("delta transforms"));
    }
}

#[test]
fn blender_53_reflected_scale_flips_triangle_winding() {
    let scene = blend::scene(&blend_50_fixture::blend_53_reflected()).unwrap();
    let indices: Vec<_> = scene["geometry"]["indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|index| index.as_u64().unwrap())
        .collect();
    assert_eq!(indices, [0, 2, 1]);
}

#[test]
fn zstd_rejects_expansion_bomb_and_truncated_stream() {
    let payload = vec![0u8; 64 * 1024 * 1024 + 4096];
    let bomb = zstd::encode_all(&payload[..], 1).unwrap();
    assert!(blend::scene(&bomb)
        .unwrap_err()
        .contains("expanded Blender input exceeds the scene limit"));
    let valid_zstd = blend_modern_fixture::blend_35_zstd();
    let truncated = &valid_zstd[..valid_zstd.len() / 2];
    assert!(blend::scene(truncated)
        .unwrap_err()
        .contains("invalid Blender zstd stream"));
}
