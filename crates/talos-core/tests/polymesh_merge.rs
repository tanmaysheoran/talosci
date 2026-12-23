use std::fs;

use talos_core::cas::Hash;
use talos_core::objects::ActorType;
use talos_core::polymesh::view::SemanticMeshView;
use talos_core::repo::{AddOptions, TalosRepo};

#[path = "polymesh_merge/edge_cases.rs"]
mod edge_cases;
#[path = "polymesh_merge/fixtures.rs"]
mod fixtures;
#[path = "polymesh_merge/workflows.rs"]
mod workflows;

use fixtures::{
    build_strip, commit_all, mark_direct, write_points_only, write_tets_mesh, MESH_DIR,
};

#[test]
fn disjoint_direct_edits_across_different_anchors_auto_merge_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let repo = mark_direct(tmp.path(), true);

    let (base_pts, tets) = build_strip(12, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &tets);
    let s_base = commit_all(&repo, "Base A0 raw");

    repo.branch_create("rear-branch", None).unwrap();
    repo.checkout("rear-branch", false, true).unwrap();
    let mut c1_pts = base_pts.clone();
    c1_pts[11][1] += 1.0 / 128.0;
    write_points_only(&mesh_path, &c1_pts);
    repo.add(
        &[MESH_DIR.into()],
        &AddOptions {
            force_raw_cdc: true,
            ..Default::default()
        },
    )
    .unwrap();
    let s_c1 = repo
        .commit(
            "C1 forced raw anchor",
            Some("Eng"),
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();
    let mut t_pts = c1_pts.clone();
    t_pts[12][0] += 1.0 / 64.0;
    write_points_only(&mesh_path, &t_pts);
    let s_theirs = commit_all(&repo, "Theirs rear edit");

    repo.checkout("main", false, true).unwrap();
    let mut o_pts = base_pts.clone();
    o_pts[0][0] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &o_pts);
    let s_ours = commit_all(&repo, "Ours front edit");

    let rep = repo
        .merge_v2("rear-branch", Some("Eng"), "default")
        .unwrap();
    assert_eq!(rep.status, "merged");
    assert!(!rep.pending);
    let merged_id = rep.published_snapshot.unwrap();
    let (_, snap) = repo.get_snapshot(&merged_id.to_hex()).unwrap();
    assert_eq!(snap.parents, vec![s_ours, s_theirs]);

    let view = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(view.points.point(0)[0], o_pts[0][0]);
    assert_eq!(view.points.point(11)[1], c1_pts[11][1]);
    assert_eq!(view.points.point(12)[0], t_pts[12][0]);

    for rev in [s_base, s_c1, s_ours, s_theirs, merged_id] {
        repo.checkout(&rev.to_hex(), false, true).unwrap();
        assert!(SemanticMeshView::open(&mesh_path).is_ok());
    }
}

#[test]
fn shared_cell_requires_approval_survives_restart_guards_bypasses_and_rejects_stale_source() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let repo = mark_direct(tmp.path(), false);

    let tet_b = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let tet_cells = vec![[0, 1, 2, 3]];
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &tet_b, &tet_cells);
    commit_all(&repo, "Base tet");

    repo.branch_create("theirs", None).unwrap();
    repo.checkout("theirs", false, true).unwrap();
    let mut t_pts = tet_b.clone();
    t_pts[0][2] = 0.1;
    write_points_only(&mesh_path, &t_pts);
    commit_all(&repo, "Raise origin to 0.1");

    repo.checkout("main", false, true).unwrap();
    let mut o_pts = tet_b.clone();
    o_pts[3][2] = 0.9;
    write_points_only(&mesh_path, &o_pts);
    commit_all(&repo, "Lower apex to 0.9");

    let rep = repo.merge_v2("theirs", Some("Eng"), "default").unwrap();
    assert_eq!(rep.status, "conflict");
    assert!(rep.pending);
    let mm = rep.mesh_merge.unwrap();
    assert_eq!(mm.phase, "needs_review");
    assert_eq!(mm.groups[0].outcome, "possible_auto_merge");
    let cid = mm.groups[0].candidate_id.unwrap();

    assert_eq!(
        SemanticMeshView::open(&mesh_path).unwrap().points.point(0)[2],
        0.0
    );
    assert!(repo.resolve(&format!("{MESH_DIR}/points"), "ours").is_err());
    assert!(repo
        .add(&[format!("{MESH_DIR}/points")], &AddOptions::default())
        .is_err());
    assert!(repo
        .commit("Bypass", None, ActorType::Human, vec![], None, vec![])
        .is_err());
    assert!(repo.checkout("theirs", false, true).is_err());

    let preview = repo.mesh_merge_preview(MESH_DIR, "result", 1000).unwrap();
    assert_eq!(preview.exact_triangle_count, 4);
    assert!(!preview.truncated);

    repo.gc_with_options(false, true, true, &[]).unwrap();
    assert!(TalosRepo::fsck(tmp.path()).unwrap().errors.is_empty());

    drop(repo);
    let reopened = TalosRepo::open(tmp.path()).unwrap();
    let pending = reopened.pending_mesh_merge().unwrap().unwrap();
    assert_eq!(pending.groups[0].candidate_id, Some(cid));

    let done = reopened
        .accept_auto_mesh_merge(
            &cid.to_hex(),
            Some(pending.generation),
            Some("Reviewer"),
            Some("req-1"),
        )
        .unwrap();
    assert_eq!(done.status, "merged");
    assert!(!done.pending);
    let view = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(view.points.point(0)[2], 0.1);
    assert_eq!(view.points.point(3)[2], 0.9);
}

#[test]
fn regional_conflict_preserves_independent_edits_and_inversion_is_always_blocked() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let repo = mark_direct(tmp.path(), false);

    let (base_pts, tets) = build_strip(12, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &tets);
    commit_all(&repo, "Base strip");

    repo.branch_create("side", None).unwrap();
    repo.checkout("side", false, true).unwrap();
    let mut t_pts = base_pts.clone();
    t_pts[12][0] += 1.0 / 64.0;
    t_pts[3][2] -= 1.0 / 64.0;
    t_pts[6][1] += 1.0 / 64.0;
    write_points_only(&mesh_path, &t_pts);
    commit_all(&repo, "Side edits");

    repo.checkout("main", false, true).unwrap();
    let mut o_pts = base_pts.clone();
    o_pts[0][0] -= 1.0 / 64.0;
    o_pts[3][2] -= 1.0 / 64.0;
    o_pts[6][1] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &o_pts);
    commit_all(&repo, "Main edits");

    let rep = repo.merge_v2("side", Some("Eng"), "default").unwrap();
    assert!(rep.pending);
    let mm = rep.mesh_merge.unwrap();
    assert_eq!(mm.groups[0].outcome, "conflict");
    let regions = repo.mesh_merge_regions(MESH_DIR, Some(0), 100).unwrap();
    let conflict = regions
        .regions
        .iter()
        .find(|r| !r.divergent_points.is_empty())
        .unwrap();

    let resolved = repo
        .resolve_mesh_region(
            MESH_DIR,
            &conflict.region_id,
            "theirs",
            Some(mm.generation),
            Some("Eng"),
            Some("req-reg-1"),
        )
        .unwrap();
    let cid = resolved.groups[0].candidate_id.unwrap().to_hex();
    let done = repo
        .accept_auto_mesh_merge(
            &cid,
            Some(resolved.generation),
            Some("Eng"),
            Some("req-acc-1"),
        )
        .unwrap();
    assert_eq!(done.status, "merged");
    let v = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v.points.point(0)[0], o_pts[0][0]);
    assert_eq!(v.points.point(3)[2], o_pts[3][2]);
    assert_eq!(v.points.point(6)[1], t_pts[6][1]);
    assert_eq!(v.points.point(12)[0], t_pts[12][0]);

    let inv_tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(inv_tmp.path(), true).unwrap();
    let cfg_path = inv_tmp.path().join(".talos/config.toml");
    let mut cfg = talos_core::repo::config::RepoConfig::load(&cfg_path).unwrap();
    cfg.merge.mesh.authoritative_paths = vec![MESH_DIR.into()];
    cfg.merge.mesh.overlapping_regions = "validated".into();
    cfg.save(&cfg_path).unwrap();
    let inv_repo = TalosRepo::open(inv_tmp.path()).unwrap();

    let tet_b = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let inv_mesh = inv_repo.root().join(MESH_DIR);
    write_tets_mesh(&inv_mesh, &tet_b, &[[0, 1, 2, 3]]);
    commit_all(&inv_repo, "Base tet");

    inv_repo.branch_create("inv", None).unwrap();
    inv_repo.checkout("inv", false, true).unwrap();
    let mut inv_t = tet_b.clone();
    inv_t[0][2] = 0.6;
    write_points_only(&inv_mesh, &inv_t);
    commit_all(&inv_repo, "Raise origin to 0.6");

    inv_repo.checkout("main", false, true).unwrap();
    let mut inv_o = tet_b.clone();
    inv_o[3][2] = 0.4;
    write_points_only(&inv_mesh, &inv_o);
    commit_all(&inv_repo, "Lower apex to 0.4");

    let inv_rep = inv_repo.merge_v2("inv", Some("Eng"), "default").unwrap();
    assert!(inv_rep.pending);
    let inv_mm = inv_rep.mesh_merge.unwrap();
    assert_eq!(inv_mm.groups[0].outcome, "conflict");
    assert!(inv_mm.groups[0].candidate_id.is_none());
    assert!(inv_mm.groups[0]
        .reason_codes
        .contains(&"inverted_cell".to_string()));

    let user_note = inv_repo.root().join("my-local-note.txt");
    fs::write(&user_note, b"preserve me").unwrap();
    let aborted = inv_repo.finish_merge(true).unwrap();
    assert_eq!(aborted.status, "aborted");
    assert_eq!(fs::read(&user_note).unwrap(), b"preserve me");
    assert!(inv_repo.pending_mesh_merge().unwrap().is_none());
    let _ = Hash::ZERO;
}
