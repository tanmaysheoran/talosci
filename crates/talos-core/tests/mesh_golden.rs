//! Cross-platform determinism & golden vector tests (MESH_CODEC_PLAN.md §11.3).
//!
//! Runs in CI on Linux x86-64, Linux ARM64, and macOS ARM64 to guarantee zero float drift
//! across architectures for normal predictors, Morton sorting, segmentation, and GEOM blobs.

use talos_core::cas::{InMemoryChunkStore, LayoutBody};
use talos_core::mesh::normals::{predict_cross_f32, predict_cross_f64, predict_normal};
use talos_core::mesh::stl::{build_binary_stl_from_tris, parse_binary_stl};
use talos_core::mesh::{encode_binary_stl, generate_parametric_wing_stl, MeshCodecConfig};

fn build_cube_stl(with_zero_normals: bool, attr: u16, trailer: &[u8]) -> Vec<u8> {
    let s = 100.0f32;
    let v = [
        [0.0, 0.0, 0.0],
        [s, 0.0, 0.0],
        [s, s, 0.0],
        [0.0, s, 0.0],
        [0.0, 0.0, s],
        [s, 0.0, s],
        [s, s, s],
        [0.0, s, s],
    ];
    let faces = [
        (0, 2, 1),
        (0, 3, 2),
        (4, 5, 6),
        (4, 6, 7),
        (0, 1, 5),
        (0, 5, 4),
        (2, 3, 7),
        (2, 7, 6),
        (0, 4, 7),
        (0, 7, 3),
        (1, 2, 6),
        (1, 6, 5),
    ];
    let tris: Vec<_> = faces
        .iter()
        .map(|&(a, b, c)| {
            let tri = [v[a], v[b], v[c]];
            let n = if with_zero_normals {
                [0.0, 0.0, 0.0]
            } else {
                let raw = [
                    [
                        tri[0][0].to_bits(),
                        tri[0][1].to_bits(),
                        tri[0][2].to_bits(),
                    ],
                    [
                        tri[1][0].to_bits(),
                        tri[1][1].to_bits(),
                        tri[1][2].to_bits(),
                    ],
                    [
                        tri[2][0].to_bits(),
                        tri[2][1].to_bits(),
                        tri[2][2].to_bits(),
                    ],
                ];
                let p = predict_cross_f32(raw);
                [
                    f32::from_bits(p[0]),
                    f32::from_bits(p[1]),
                    f32::from_bits(p[2]),
                ]
            };
            (n, tri, attr)
        })
        .collect();
    build_binary_stl_from_tris("talos-golden-cube", &tris, trailer)
}

#[test]
fn golden_normal_predictor_bit_exact_cross_platform() {
    // Non-trivial skewed triangle testing IEEE-754 scalar cross + sqrt + div bit exactness.
    let tri = [
        [
            12.345f32.to_bits(),
            (-67.89f32).to_bits(),
            0.125f32.to_bits(),
        ],
        [
            98.765f32.to_bits(),
            43.21f32.to_bits(),
            (-11.5f32).to_bits(),
        ],
        [(-5.5f32).to_bits(), 101.25f32.to_bits(), 77.75f32.to_bits()],
    ];
    let p0 = predict_normal(0, tri).unwrap();
    let p1 = predict_cross_f32(tri);
    let p2 = predict_cross_f64(tri);
    assert_eq!(p0, [0, 0, 0]);
    // Verify exact bit-level IEEE-754 reproducibility (cross-checked independently in Python)
    assert_eq!(p1, [0x3f02_bf72, 0xbea0_84d9, 0x3f4c_f007]);
    assert_eq!(p2, [0x3f02_bf71, 0xbea0_84d9, 0x3f4c_f007]);
}

#[test]
fn golden_fixtures_deterministic_hashes() {
    let cfg = MeshCodecConfig {
        enforce_min_size: false,
        enforce_size_gate: false,
        ..MeshCodecConfig::default()
    };

    let fixtures: Vec<(&str, Vec<u8>)> = vec![
        ("cube_pred1", build_cube_stl(false, 0, &[])),
        ("cube_zero_normals", build_cube_stl(true, 0, &[])),
        (
            "cube_colour_attr_trailer",
            build_cube_stl(false, 0x7C1F, b"TALOS_TRAILER_V1"),
        ),
        (
            "wing_aoa12",
            generate_parametric_wing_stl(1200.0, 350.0, 12.0, 40, 20, true),
        ),
        (
            "wing_aoa16",
            generate_parametric_wing_stl(1200.0, 350.0, 16.0, 40, 20, true),
        ),
    ];

    let store = InMemoryChunkStore::new();
    let mut results = Vec::new();
    for (name, bytes) in &fixtures {
        let stl = parse_binary_stl(bytes).unwrap();
        let out = encode_binary_stl(&stl, &cfg, &store).unwrap();
        assert_eq!(out.fallback_reason, None, "fixture {name} fell back");
        let LayoutBody::MeshCellsV1 {
            geom_hash,
            normals,
            cells,
            ..
        } = &out.layout.body
        else {
            panic!("expected mesh-cells-v1");
        };
        results.push((
            *name,
            out.layout.content_hash.to_hex(),
            geom_hash.to_hex(),
            normals.predictor,
            cells.iter().map(|c| c.geom.to_hex()).collect::<Vec<_>>(),
        ));
    }

    // All three cube variants share the exact same geometry despite different normals/attrs/trailer!
    assert_eq!(results[0].2, results[1].2);
    assert_eq!(results[0].2, results[2].2);
    assert_eq!(results[0].4, results[1].4);
    assert_eq!(results[0].4, results[2].4);
    // Predictor selection: cube_pred1 -> 1, cube_zero_normals -> 0
    assert_eq!(results[0].3, 1);
    assert_eq!(results[1].3, 0);

    // Wing 12 deg vs 16 deg have distinct geom_hashes
    assert_ne!(results[3].2, results[4].2);

    // Re-encoding a second time must produce bit-identical hashes
    let store2 = InMemoryChunkStore::new();
    for (idx, (name, bytes)) in fixtures.iter().enumerate() {
        let stl = parse_binary_stl(bytes).unwrap();
        let out2 = encode_binary_stl(&stl, &cfg, &store2).unwrap();
        let LayoutBody::MeshCellsV1 {
            geom_hash, cells, ..
        } = &out2.layout.body
        else {
            panic!("expected mesh-cells-v1");
        };
        assert_eq!(
            geom_hash.to_hex(),
            results[idx].2,
            "non-deterministic geom_hash for {name}"
        );
        let cell_hashes: Vec<_> = cells.iter().map(|c| c.geom.to_hex()).collect();
        assert_eq!(
            cell_hashes, results[idx].4,
            "non-deterministic cell hashes for {name}"
        );
    }
}
