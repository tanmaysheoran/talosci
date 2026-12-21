use super::*;
use crate::cas::InMemoryChunkStore;
use crate::mesh::diff::diff_mesh_layouts;
use crate::mesh::normals::PREDICTOR_CROSS_F32;
use crate::mesh::preview::decode_preview;
use proptest::prelude::*;
use rand::seq::SliceRandom;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use std::collections::HashMap;

#[test]
fn canonical_wing_has_trivial_aux_and_identity_ord_and_exact_roundtrip() {
    let bytes = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 40, 24, true);
    assert!(bytes.len() > SINGLE_CHUNK_THRESHOLD);

    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig::default();
    let out = encode_file(
        "cad/rear_wing.stl",
        ArtifactKind::CadStl,
        &bytes,
        &cfg,
        &store,
    )
    .unwrap();

    assert_eq!(out.fallback_reason, None);
    let LayoutBody::MeshCellsV1 {
        aux,
        ord,
        normals,
        cells,
        ..
    } = &out.layout.body
    else {
        panic!("expected mesh-cells-v1 layout");
    };
    assert_eq!(*aux, AuxStreamLayout::Trivial);
    assert_eq!(*ord, OrdStreamLayout::Identity);
    assert_eq!(normals.predictor, PREDICTOR_CROSS_F32);
    assert!(!cells.is_empty());

    let meta = out.semantic_meta.unwrap();
    assert!(meta.watertight, "parametric wing must be watertight");

    let restored = decode_layout(&out.layout, &store).unwrap();
    assert_eq!(restored, bytes);

    let preview = decode_preview(&out.layout, &store, 400).unwrap();
    assert!(preview.decimated);
    assert!(preview.preview_triangle_count <= 400);
    assert!(preview.preview_triangle_count > 20);
    assert_eq!(preview.normals.len(), preview.positions.len());
}

#[test]
fn shuffled_and_rotated_reexport_reuses_100pct_geom_chunks() {
    let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 45, 24, false);
    let mut stl_b = parse_binary_stl(&raw_a).unwrap();

    let mut rng = ChaCha8Rng::seed_from_u64(0x5EED_1234);
    let mut perm: Vec<usize> = (0..stl_b.vertices.len()).collect();
    perm.shuffle(&mut rng);

    let mut new_verts = Vec::with_capacity(perm.len());
    let mut new_norms = Vec::with_capacity(perm.len());
    let mut new_attrs = Vec::with_capacity(perm.len());
    for (i, &p) in perm.iter().enumerate() {
        let v = stl_b.vertices[p];
        let rotated = match i % 3 {
            0 => v,
            1 => [v[1], v[2], v[0]],
            _ => [v[2], v[0], v[1]],
        };
        new_verts.push(rotated);
        new_norms.push([0, 0, 0]);
        new_attrs.push((i % 7) as u16);
    }
    stl_b.header[0] ^= 0x55;
    stl_b.vertices = new_verts;
    stl_b.normals = new_norms;
    stl_b.attrs = new_attrs;
    stl_b.trailer = b"re-exported-by-cad-v2".to_vec();
    let raw_b = stl_b.to_bytes();

    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig::default();
    let out_a = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
    let out_b = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

    assert_eq!(decode_layout(&out_a.layout, &store).unwrap(), raw_a);
    assert_eq!(decode_layout(&out_b.layout, &store).unwrap(), raw_b);

    let diff = diff_mesh_layouts(&out_a.layout, &out_b.layout, &store).unwrap();
    assert!(diff.geometry_identical);
    assert_eq!(diff.cells_decoded_a, 0);
    assert_eq!(diff.cells_decoded_b, 0);
    assert_eq!(diff.cell_reuse_ratio, 1.0);
    let pdelta = diff.presentation_delta.unwrap();
    assert!(pdelta.header_changed);
    assert!(pdelta.order_changed);
    assert!(pdelta.normals_or_attrs_changed);
}

#[test]
fn flap_angle_change_reuses_geom_chunks_and_diff_matches_bruteforce() {
    let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 400, 60, true);
    let raw_b = generate_parametric_wing_stl(1200.0, 350.0, 15.0, 400, 60, true);

    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig::default();
    let out_a = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
    let out_b = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

    let diff = diff_mesh_layouts(&out_a.layout, &out_b.layout, &store).unwrap();
    assert!(!diff.geometry_identical);
    assert!(
        diff.cell_reuse_ratio > 0.30,
        "expected >30% cell reuse on full-span flap AoA change, got {:.2}% ({}/{})",
        diff.cell_reuse_ratio * 100.0,
        diff.cells_reused,
        diff.cells_b
    );
    assert!(!diff.added.is_empty());
    assert_eq!(diff.added.len(), diff.removed.len());

    let stl_a = parse_binary_stl(&raw_a).unwrap();
    let stl_b = parse_binary_stl(&raw_b).unwrap();
    let sa = canonicalize_and_sort(&stl_a);
    let sb = canonicalize_and_sort(&stl_b);
    let mut counts: HashMap<[u128; 3], i64> = HashMap::new();
    for t in &sa {
        *counts.entry(t.keys).or_insert(0) -= 1;
    }
    for t in &sb {
        *counts.entry(t.keys).or_insert(0) += 1;
    }
    let bf_added: usize = counts
        .values()
        .filter(|&&v| v > 0)
        .map(|&v| v as usize)
        .sum();
    let bf_removed: usize = counts
        .values()
        .filter(|&&v| v < 0)
        .map(|&v| (-v) as usize)
        .sum();
    assert_eq!(diff.added.len(), bf_added);
    assert_eq!(diff.removed.len(), bf_removed);

    let mut stl_local = stl_a.clone();
    let mut edited = 0usize;
    for tri in &mut stl_local.vertices {
        let y0 = f32::from_bits(tri[0][1]);
        if y0 > 570.0 && edited < 50 {
            let z = f32::from_bits(tri[0][2]) + 2.5;
            tri[0][2] = z.to_bits();
            edited += 1;
        }
    }
    let raw_local = stl_local.to_bytes();
    let out_local =
        encode_file("wing.stl", ArtifactKind::CadStl, &raw_local, &cfg, &store).unwrap();
    let diff_local = diff_mesh_layouts(&out_a.layout, &out_local.layout, &store).unwrap();
    assert!(
        diff_local.cell_reuse_ratio > 0.80,
        "expected >80% cell reuse on localized wingtip edit, got {:.2}% ({}/{})",
        diff_local.cell_reuse_ratio * 100.0,
        diff_local.cells_reused,
        diff_local.cells_b
    );
}

#[test]
fn forced_raw_respects_stl_inspection_budget() {
    let raw = generate_parametric_wing_stl(1000.0, 300.0, 10.0, 40, 20, true);
    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig {
        max_bytes: raw.len() - 1,
        enabled: false,
        ..MeshCodecConfig::default()
    };
    let out = encode_file("wing.stl", ArtifactKind::CadStl, &raw, &cfg, &store).unwrap();
    assert_eq!(out.fallback_reason, Some(FallbackReason::TooLarge));
    assert!(out.semantic_meta.is_none());
    assert_eq!(decode_layout(&out.layout, &store).unwrap(), raw);
}

#[test]
fn forced_roundtrip_mismatch_falls_back_cleanly() {
    let raw = generate_parametric_wing_stl(1000.0, 300.0, 10.0, 40, 20, true);
    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig {
        force_roundtrip_mismatch: true,
        ..MeshCodecConfig::default()
    };
    let out = encode_file("wing.stl", ArtifactKind::CadStl, &raw, &cfg, &store).unwrap();
    assert_eq!(out.fallback_reason, Some(FallbackReason::RoundtripMismatch));
    assert_eq!(out.layout.encoding_name(), "raw-cdc");
    assert_eq!(decode_layout(&out.layout, &store).unwrap(), raw);
}

fn special_float_bits() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0.0f32.to_bits()),
        Just((-0.0f32).to_bits()),
        Just(1.0f32.to_bits()),
        Just((-1.0f32).to_bits()),
        Just(f32::INFINITY.to_bits()),
        Just(f32::NEG_INFINITY.to_bits()),
        Just(0x7FC0_0001u32),
        Just(0xFFC0_1234u32),
        Just(0x0000_0001u32),
        Just(0x8000_0001u32),
        (-1000.0f32..1000.0f32).prop_map(f32::to_bits),
    ]
}

fn arb_binary_stl() -> impl Strategy<Value = BinaryStl> {
    (1usize..40, prop::collection::vec(any::<u8>(), 0..32)).prop_flat_map(|(n, trailer)| {
        let pool_len = (n / 2).max(3);
        (
            prop::array::uniform32(any::<u8>()),
            prop::collection::vec(
                [
                    special_float_bits(),
                    special_float_bits(),
                    special_float_bits(),
                ],
                pool_len,
            ),
            prop::collection::vec((0..pool_len, 0..pool_len, 0..pool_len), n),
            prop::collection::vec(
                [
                    special_float_bits(),
                    special_float_bits(),
                    special_float_bits(),
                ],
                n,
            ),
            prop::collection::vec(any::<u16>(), n),
            Just(trailer),
        )
            .prop_map(move |(hdr32, pool, tri_idx, norms, attrs, trailer)| {
                let mut header = [0u8; STL_HEADER_LEN];
                header[..32].copy_from_slice(&hdr32);
                let vertices = tri_idx
                    .into_iter()
                    .map(|(a, b, c)| [pool[a], pool[b], pool[c]])
                    .collect();
                BinaryStl {
                    header,
                    declared_count: n as u32,
                    normals: norms,
                    vertices,
                    attrs,
                    trailer,
                }
            })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn prop_byte_exact_roundtrip_and_determinism(stl in arb_binary_stl()) {
        let raw = stl.to_bytes();
        let store1 = InMemoryChunkStore::new();
        let store2 = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig {
            enforce_min_size: false,
            enforce_size_gate: false,
            ..MeshCodecConfig::default()
        };
        let out1 = encode_binary_stl(&stl, &cfg, &store1).unwrap();
        let out2 = encode_binary_stl(&stl, &cfg, &store2).unwrap();

        prop_assert_eq!(out1.fallback_reason, None);
        prop_assert_eq!(&out1.layout, &out2.layout);

        let dec = decode_layout(&out1.layout, &store1).unwrap();
        prop_assert_eq!(dec, raw);
    }

    #[test]
    fn prop_order_rotation_and_presentation_invariance(stl in arb_binary_stl(), seed in any::<u64>()) {
        let mut stl2 = stl.clone();
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut perm: Vec<usize> = (0..stl2.vertices.len()).collect();
        perm.shuffle(&mut rng);

        let mut verts = Vec::with_capacity(perm.len());
        let mut norms = Vec::with_capacity(perm.len());
        let mut attrs = Vec::with_capacity(perm.len());
        for (i, &p) in perm.iter().enumerate() {
            let v = stl.vertices[p];
            verts.push(match i % 3 {
                0 => v,
                1 => [v[1], v[2], v[0]],
                _ => [v[2], v[0], v[1]],
            });
            norms.push([0x1234_5678, 0, 0x8000_0000]);
            attrs.push(0xBEEF);
        }
        stl2.header[0] ^= 0xAA;
        stl2.vertices = verts;
        stl2.normals = norms;
        stl2.attrs = attrs;
        stl2.trailer.push(0x42);

        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig {
            enforce_min_size: false,
            enforce_size_gate: false,
            ..MeshCodecConfig::default()
        };
        let o1 = encode_binary_stl(&stl, &cfg, &store).unwrap();
        let o2 = encode_binary_stl(&stl2, &cfg, &store).unwrap();

        let (gh1, c1) = match &o1.layout.body {
            LayoutBody::MeshCellsV1 { geom_hash, cells, .. } => (*geom_hash, cells.clone()),
            _ => unreachable!(),
        };
        let (gh2, c2) = match &o2.layout.body {
            LayoutBody::MeshCellsV1 { geom_hash, cells, .. } => (*geom_hash, cells.clone()),
            _ => unreachable!(),
        };
        prop_assert_eq!(gh1, gh2);
        let h1: Vec<_> = c1.iter().map(|c| c.geom).collect();
        let h2: Vec<_> = c2.iter().map(|c| c.geom).collect();
        prop_assert_eq!(h1, h2);
    }

    #[test]
    fn prop_diff_exactness_matches_bruteforce(stl_a in arb_binary_stl(), stl_b in arb_binary_stl()) {
        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig {
            enforce_min_size: false,
            enforce_size_gate: false,
            ..MeshCodecConfig::default()
        };
        let oa = encode_binary_stl(&stl_a, &cfg, &store).unwrap();
        let ob = encode_binary_stl(&stl_b, &cfg, &store).unwrap();
        let diff = diff_mesh_layouts(&oa.layout, &ob.layout, &store).unwrap();

        let sa = canonicalize_and_sort(&stl_a);
        let sb = canonicalize_and_sort(&stl_b);
        let mut counts: HashMap<[u128; 3], i64> = HashMap::new();
        for t in &sa {
            *counts.entry(t.keys).or_insert(0) -= 1;
        }
        for t in &sb {
            *counts.entry(t.keys).or_insert(0) += 1;
        }
        let bf_added: usize = counts.values().filter(|&&v| v > 0).map(|&v| v as usize).sum();
        let bf_removed: usize = counts.values().filter(|&&v| v < 0).map(|&v| (-v) as usize).sum();
        prop_assert_eq!(diff.added.len(), bf_added);
        prop_assert_eq!(diff.removed.len(), bf_removed);
    }

    #[test]
    fn prop_geom_blob_uniqueness(stl in arb_binary_stl(), byte_pos in any::<usize>(), flip in 1u8..=255u8) {
        let sorted = canonicalize_and_sort(&stl);
        let enc = encode_cell_geom(&sorted).unwrap();
        let orig_dec = decode_cell_geom(&enc.bytes).unwrap();
        let orig_tris: Vec<[[u32; 3]; 3]> = orig_dec
            .triangles
            .iter()
            .map(|&[a, b, c]| [
                orig_dec.vertices[a as usize],
                orig_dec.vertices[b as usize],
                orig_dec.vertices[c as usize],
            ])
            .collect();

        let mut mutated = enc.bytes.clone();
        let idx = byte_pos % mutated.len();
        mutated[idx] ^= flip;

        if let Ok(mut_dec) = decode_cell_geom(&mutated) {
            let mut_tris: Vec<[[u32; 3]; 3]> = mut_dec
                .triangles
                .iter()
                .map(|&[a, b, c]| [
                    mut_dec.vertices[a as usize],
                    mut_dec.vertices[b as usize],
                    mut_dec.vertices[c as usize],
                ])
                .collect();
            prop_assert_ne!(
                orig_tris,
                mut_tris,
                "mutated GEOM blob decoded to identical triangle set (violates uniqueness)"
            );
        }
    }
}

#[test]
fn locality_replacing_k_triangles_changes_bounded_chunks() {
    let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 260, 50, true);
    let stl_a = parse_binary_stl(&raw_a).unwrap();
    let mut stl_b = stl_a.clone();
    let k = 5usize;
    let stride = stl_b.vertices.len() / (k + 1);
    for j in 1..=k {
        let idx = j * stride;
        let z = f32::from_bits(stl_b.vertices[idx][0][2]) + 1.25;
        stl_b.vertices[idx][0][2] = z.to_bits();
    }
    let raw_b = stl_b.to_bytes();

    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig::default();
    let oa = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
    let ob = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

    let diff = diff_mesh_layouts(&oa.layout, &ob.layout, &store).unwrap();
    assert!(
        diff.cells_decoded_b <= 2 * k + 2,
        "locality bound exceeded: changed {} cells for k={k} edits (total {} cells)",
        diff.cells_decoded_b,
        diff.cells_b
    );
}
