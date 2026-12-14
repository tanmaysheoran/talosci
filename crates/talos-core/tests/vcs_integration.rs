//! Integration tests covering MESH_CODEC_PLAN.md §11.5 (crash recovery, forced fallback,
//! shuffled re-export 100% GEOM reuse, flap edit dedup, GC safety) and PLAN.md Phase 1 exit criteria.

use std::fs;

use rand::seq::SliceRandom;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use talos_core::cas::{ChunkSink, Hash, LayoutBody};
use talos_core::mesh::stl::parse_binary_stl;
use talos_core::mesh::{generate_parametric_wing_stl, MeshCodecConfig};
use talos_core::objects::ActorType;
use talos_core::repo::{AddOptions, TalosRepo};

#[test]
fn crash_between_chunk_writes_and_layout_write_recovers_cleanly_via_gc() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), true).unwrap();

    // Simulate a crash mid-add: orphan chunks written to disk without a Layout/SQLite row!
    let orphan_1 = repo
        .chunks()
        .put(b"orphan-geom-chunk-before-crash")
        .unwrap();
    let orphan_2 = repo.chunks().put(b"orphan-aux-chunk-before-crash").unwrap();
    assert!(repo.chunks().chunk_path(&orphan_1.hash).exists());
    assert!(repo.chunks().chunk_path(&orphan_2.hash).exists());

    // GC cleans up orphaned crash residue cleanly
    let gc = repo.gc(false).unwrap();
    assert_eq!(gc.chunks_removed, 2);
    assert!(!repo.chunks().chunk_path(&orphan_1.hash).exists());
    assert!(!repo.chunks().chunk_path(&orphan_2.hash).exists());

    // Re-running `talos add` on a real wing STL afterwards succeeds completely
    fs::create_dir_all(dir.path().join("cad")).unwrap();
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    fs::write(dir.path().join("cad/wing.stl"), &wing).unwrap();
    let added = repo
        .add(&["cad/wing.stl".into()], &AddOptions::default())
        .unwrap();
    assert_eq!(added[0].encoding, "mesh-cells-v1");
    repo.commit(
        "Recover after crash",
        None,
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap();
    assert!(repo.mesh_verify("cad/wing.stl").unwrap().ok);
}

#[test]
fn forced_roundtrip_mismatch_hook_falls_back_to_raw_cdc_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), true).unwrap();

    fs::create_dir_all(dir.path().join("cad")).unwrap();
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    fs::write(dir.path().join("cad/wing.stl"), &wing).unwrap();

    let cfg = MeshCodecConfig {
        force_roundtrip_mismatch: true,
        ..Default::default()
    };
    let added = repo
        .add(
            &["cad/wing.stl".into()],
            &AddOptions {
                lazy: false,
                force_raw_cdc: false,
                codec_override: Some(cfg),
            },
        )
        .unwrap();
    assert_eq!(added[0].encoding, "raw-cdc");
    assert_eq!(
        added[0].fallback_reason.as_deref(),
        Some("roundtrip_mismatch")
    );
    repo.commit(
        "Fallback commit",
        None,
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap();

    // Remove working copy and restore via forced checkout — must still be byte-exact!
    fs::remove_file(dir.path().join("cad/wing.stl")).unwrap();
    repo.checkout("main", false, true).unwrap();
    assert_eq!(fs::read(dir.path().join("cad/wing.stl")).unwrap(), wing);
    assert!(repo.mesh_verify("cad/wing.stl").unwrap().ok);
}

#[test]
fn shuffled_triangle_reexport_across_commits_reuses_100pct_geom_and_keeps_same_geom_hash() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), true).unwrap();
    fs::create_dir_all(dir.path().join("cad")).unwrap();

    let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, false);
    fs::write(dir.path().join("cad/wing.stl"), &raw_a).unwrap();
    repo.add(&["cad/wing.stl".into()], &AddOptions::default())
        .unwrap();
    let c1 = repo
        .commit("Export A", None, ActorType::Human, vec![], None, vec![])
        .unwrap();

    // Shuffle triangles + rotate vertices + mutate header
    let mut stl_b = parse_binary_stl(&raw_a).unwrap();
    let mut rng = ChaCha8Rng::seed_from_u64(42);
    let mut perm: Vec<usize> = (0..stl_b.vertices.len()).collect();
    perm.shuffle(&mut rng);
    stl_b.vertices = perm
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let v = stl_b.vertices[p];
            match i % 3 {
                0 => v,
                1 => [v[1], v[2], v[0]],
                _ => [v[2], v[0], v[1]],
            }
        })
        .collect();
    stl_b.normals = perm.iter().map(|&p| stl_b.normals[p]).collect();
    stl_b.header[0] = b'X';
    let raw_b = stl_b.to_bytes();
    assert_ne!(Hash::of_bytes(&raw_a), Hash::of_bytes(&raw_b));

    fs::write(dir.path().join("cad/wing.stl"), &raw_b).unwrap();
    repo.add(&["cad/wing.stl".into()], &AddOptions::default())
        .unwrap();
    let c2 = repo
        .commit(
            "Export B shuffled",
            None,
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();

    let diff = repo.diff(&c1.to_hex(), &c2.to_hex(), false).unwrap();
    let md = diff.files[0].mesh_diff.as_ref().unwrap();
    assert!(md.geometry_identical);
    assert_eq!(md.cell_reuse_ratio, 1.0);
    assert_eq!(md.geom_bytes_reused, md.geom_bytes_total_b);

    let inspect_a = repo.mesh_inspect(&Hash::of_bytes(&raw_a).to_hex()).unwrap();
    let inspect_b = repo.mesh_inspect(&Hash::of_bytes(&raw_b).to_hex()).unwrap();
    assert_eq!(inspect_a.geom_hash, inspect_b.geom_hash);

    // Checkout both snapshots and verify exact original bytes!
    repo.checkout(&c1.to_hex(), false, false).unwrap();
    assert_eq!(fs::read(dir.path().join("cad/wing.stl")).unwrap(), raw_a);
    repo.checkout(&c2.to_hex(), false, false).unwrap();
    assert_eq!(fs::read(dir.path().join("cad/wing.stl")).unwrap(), raw_b);
}

#[test]
fn gc_keeps_live_mesh_cells_and_reclaims_deleted_branch_mesh_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), true).unwrap();
    fs::create_dir_all(dir.path().join("cad")).unwrap();

    let wing_main = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 80, 28, true);
    fs::write(dir.path().join("cad/wing.stl"), &wing_main).unwrap();
    repo.add(&["cad/wing.stl".into()], &AddOptions::default())
        .unwrap();
    repo.commit("Main wing", None, ActorType::Human, vec![], None, vec![])
        .unwrap();

    repo.branch_create("exp-delete-me", None).unwrap();
    repo.checkout("exp-delete-me", false, false).unwrap();
    let wing_exp = generate_parametric_wing_stl(1500.0, 420.0, 22.0, 80, 28, true);
    fs::write(dir.path().join("cad/wing.stl"), &wing_exp).unwrap();
    repo.add(&["cad/wing.stl".into()], &AddOptions::default())
        .unwrap();
    repo.commit("Exp wing", None, ActorType::Human, vec![], None, vec![])
        .unwrap();

    let exp_layout = repo.load_layout(&Hash::of_bytes(&wing_exp)).unwrap();
    let LayoutBody::MeshCellsV1 {
        cells: exp_cells, ..
    } = &exp_layout.body
    else {
        panic!("expected mesh-cells-v1");
    };
    let exp_geom_hash = exp_cells[0].geom;
    assert!(repo.chunks().chunk_path(&exp_geom_hash).exists());

    // Delete branch and immediately sweep via GC
    repo.checkout("main", false, false).unwrap();
    repo.branch_delete("exp-delete-me").unwrap();
    let gc = repo.gc(false).unwrap();
    assert!(gc.chunks_removed >= exp_cells.len());
    assert!(!repo.chunks().chunk_path(&exp_geom_hash).exists());

    // Live main wing still verifies 100% intact
    assert!(repo.mesh_verify("cad/wing.stl").unwrap().ok);
}
