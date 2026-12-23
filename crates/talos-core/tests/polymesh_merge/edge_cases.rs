use std::collections::BTreeMap;
use std::fs;

use talos_core::objects::{Actor, ActorType, ComputeStats, Derivation, SolverRef};
use talos_core::polymesh::view::SemanticMeshView;
use talos_core::repo::{AddOptions, TalosRepo};

use super::fixtures::{
    build_strip, commit_all, mark_direct, write_points_only, write_tets_mesh, MESH_DIR,
};

#[test]
fn stale_source_movement_and_live_edit_block_accept_and_abort() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let cfg_path = tmp.path().join(".talos/config.toml");
    let mut cfg = talos_core::repo::config::RepoConfig::load(&cfg_path).unwrap();
    cfg.merge.mesh.authoritative_paths = vec![MESH_DIR.into()];
    cfg.merge.mesh.auto_merge = "review".into();
    cfg.save(&cfg_path).unwrap();
    let repo = TalosRepo::open(tmp.path()).unwrap();

    let (base_pts, tets) = build_strip(8, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &tets);
    fs::write(repo.root().join("README.md"), b"baseline\n").unwrap();
    commit_all(&repo, "Base");

    repo.branch_create("feat", None).unwrap();
    repo.checkout("feat", false, true).unwrap();
    let mut r_pts = base_pts.clone();
    r_pts[8][0] += 1.0 / 64.0;
    write_points_only(&mesh_path, &r_pts);
    commit_all(&repo, "Feat edit");

    repo.checkout("main", false, true).unwrap();
    let mut l_pts = base_pts.clone();
    l_pts[0][0] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &l_pts);
    let main_tip = commit_all(&repo, "Main edit");

    let rep = repo.merge_v2("feat", Some("Eng"), "default").unwrap();
    assert!(rep.pending);
    let mm = rep.mesh_merge.unwrap();
    let cid = mm.groups[0].candidate_id.unwrap().to_hex();

    repo.branch_create("feat-other", Some(&main_tip.to_hex()))
        .unwrap();
    let moved_tip = repo.resolve_rev("feat-other").unwrap();
    repo.index().set_ref("refs/heads/feat", &moved_tip).unwrap();

    let accept_err = repo
        .accept_auto_mesh_merge(&cid, Some(mm.generation), Some("Eng"), None)
        .unwrap_err();
    assert!(
        accept_err.to_string().contains("moved") || accept_err.to_string().contains("stale"),
        "unexpected error: {accept_err}"
    );

    let orig_points = fs::read(mesh_path.join("points")).unwrap();
    let mut edited_pts = l_pts.clone();
    edited_pts[1][2] += 1.0 / 32.0;
    write_points_only(&mesh_path, &edited_pts);
    let abort_err = repo.finish_merge(true).unwrap_err();
    assert!(
        abort_err.to_string().contains("local_edits"),
        "unexpected abort error: {abort_err}"
    );

    fs::write(mesh_path.join("points"), orig_points).unwrap();
    fs::write(repo.root().join("README.md"), b"unrelated live edit\n").unwrap();
    repo.finish_merge(true).unwrap();
    assert!(repo.pending_mesh_merge().unwrap().is_none());
    assert_eq!(
        fs::read(repo.root().join("README.md")).unwrap(),
        b"unrelated live edit\n"
    );
}

#[test]
fn multiple_derivation_receipts_with_same_key_survive_gc() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(tmp.path(), true).unwrap();
    let (pts, tets) = build_strip(3, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &pts, &tets);
    fs::write(repo.root().join("settings.txt"), b"v1\n").unwrap();
    let added = repo.add(&[".".into()], &AddOptions::default()).unwrap();
    let by_path: BTreeMap<_, _> = added
        .iter()
        .map(|r| (r.path.clone(), r.artifact_id))
        .collect();
    let inputs = BTreeMap::from([("settings.txt".to_string(), by_path["settings.txt"])]);
    let mut outputs_a = BTreeMap::new();
    for name in ["points", "faces", "owner", "neighbour", "boundary"] {
        let p = format!("{MESH_DIR}/{name}");
        outputs_a.insert(p.clone(), by_path[&p]);
    }
    let params = serde_json::json!({"schema_version": 1, "mesh": "tet"});
    let key = Derivation::compute_key("polymesh-generate-v1", &inputs, &params, "sha256:s1");

    let d1 = Derivation {
        obj_type: "derivation".into(),
        derivation_key: key,
        stage: "polymesh-generate-v1".into(),
        profile: "default".into(),
        inputs: inputs.clone(),
        params: params.clone(),
        solver: SolverRef {
            name: "mesher".into(),
            version: "1.0".into(),
            digest: "sha256:s1".into(),
        },
        outputs: outputs_a,
        metrics: serde_json::json!({"run": 1}),
        compute: ComputeStats::default(),
        actor: Actor {
            actor_type: ActorType::Ci,
            id: "worker-1".into(),
        },
        created_at: "2026-12-23T00:00:01Z".into(),
    };
    let id1 = repo.record_derivation(&d1).unwrap();
    repo.commit(
        "Receipt 1",
        Some("CI"),
        ActorType::Ci,
        vec![id1],
        None,
        vec![],
    )
    .unwrap();

    repo.branch_create("rerun", None).unwrap();
    repo.checkout("rerun", false, true).unwrap();
    let mut pts_b = pts.clone();
    pts_b[0][0] -= 1.0 / 128.0;
    write_points_only(&mesh_path, &pts_b);
    let added_b = repo.add(&[".".into()], &AddOptions::default()).unwrap();
    let by_path_b: BTreeMap<_, _> = added_b
        .iter()
        .map(|r| (r.path.clone(), r.artifact_id))
        .collect();
    let mut outputs_b = BTreeMap::new();
    for name in ["points", "faces", "owner", "neighbour", "boundary"] {
        let p = format!("{MESH_DIR}/{name}");
        let id = by_path_b.get(&p).copied().unwrap_or_else(|| by_path[&p]);
        outputs_b.insert(p, id);
    }
    let d2 = Derivation {
        outputs: outputs_b,
        metrics: serde_json::json!({"run": 2}),
        created_at: "2026-12-23T00:00:02Z".into(),
        ..d1
    };
    let id2 = repo.record_derivation(&d2).unwrap();
    assert_ne!(id1, id2);
    repo.commit(
        "Receipt 2",
        Some("CI"),
        ActorType::Ci,
        vec![id2],
        None,
        vec![],
    )
    .unwrap();

    repo.gc(false).unwrap();
    let receipts = repo.index().list_derivation_receipts_by_key(&key).unwrap();
    assert_eq!(receipts.len(), 2);
    assert!(repo.objects().exists(&id1));
    assert!(repo.objects().exists(&id2));
}

#[test]
fn verified_permutation_merges_and_symmetric_permutation_rejects() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let cfg_path = tmp.path().join(".talos/config.toml");
    let mut cfg = talos_core::repo::config::RepoConfig::load(&cfg_path).unwrap();
    cfg.merge.mesh.authoritative_paths = vec![MESH_DIR.into()];
    cfg.merge.mesh.allow_permutation = true;
    cfg.save(&cfg_path).unwrap();
    let repo = TalosRepo::open(tmp.path()).unwrap();

    let (mut base_pts, base_tets) = build_strip(5, 2, 1);
    for (i, p) in base_pts.iter_mut().enumerate() {
        p[0] += (i as f64) * 1e-4;
        p[1] += ((i % 7) as f64) * 1e-4;
        p[2] += ((i % 5) as f64) * 1e-4;
    }
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &base_tets);
    commit_all(&repo, "Asymmetric base");

    let n = base_pts.len();
    let perm_pt = |i: usize| n - 1 - i;
    repo.branch_create("reordered", None).unwrap();
    repo.checkout("reordered", false, true).unwrap();
    let mut right_pts = base_pts.clone();
    right_pts[5][0] += 1.0 / 64.0;
    let mut rev_pts = vec![[0.0; 3]; n];
    for (i, &p) in right_pts.iter().enumerate() {
        rev_pts[perm_pt(i)] = p;
    }
    let rev_tets: Vec<[u32; 4]> = base_tets
        .iter()
        .rev()
        .map(|t| {
            [
                perm_pt(t[0] as usize) as u32,
                perm_pt(t[1] as usize) as u32,
                perm_pt(t[2] as usize) as u32,
                perm_pt(t[3] as usize) as u32,
            ]
        })
        .collect();
    write_tets_mesh(&mesh_path, &rev_pts, &rev_tets);
    commit_all(&repo, "Permuted and edited right");

    repo.checkout("main", false, true).unwrap();
    let mut left_pts = base_pts.clone();
    left_pts[0][0] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &left_pts);
    commit_all(&repo, "Edited left");

    let rep = repo.merge_v2("reordered", Some("Eng"), "default").unwrap();
    assert!(rep.pending);
    let mm = rep.mesh_merge.unwrap();
    assert_eq!(mm.groups[0].identity, "verified_permutation");
    assert_eq!(mm.groups[0].outcome, "possible_auto_merge");
    let cid = mm.groups[0].candidate_id.unwrap().to_hex();
    let merged = repo
        .accept_auto_mesh_merge(&cid, Some(mm.generation), Some("Eng"), None)
        .unwrap();
    assert_eq!(merged.status, "merged");
    let v = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v.points.point(0)[0], left_pts[0][0]);
    assert_eq!(v.points.point(5)[0], right_pts[5][0]);

    let sym_tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(sym_tmp.path(), true).unwrap();
    let sym_cfg = sym_tmp.path().join(".talos/config.toml");
    let mut c2 = talos_core::repo::config::RepoConfig::load(&sym_cfg).unwrap();
    c2.merge.mesh.authoritative_paths = vec![MESH_DIR.into()];
    c2.merge.mesh.allow_permutation = true;
    c2.save(&sym_cfg).unwrap();
    let srepo = TalosRepo::open(sym_tmp.path()).unwrap();
    let sym_pts = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [10.0, 0.0, 0.0],
        [11.0, 0.0, 0.0],
        [10.0, 1.0, 0.0],
        [10.0, 0.0, 1.0],
    ];
    let sym_tets = vec![[0, 1, 2, 3], [4, 5, 6, 7]];
    let sp = srepo.root().join(MESH_DIR);
    write_tets_mesh(&sp, &sym_pts, &sym_tets);
    commit_all(&srepo, "Symmetric base");
    srepo.branch_create("swap", None).unwrap();
    srepo.checkout("swap", false, true).unwrap();
    let swapped_pts = vec![
        sym_pts[4], sym_pts[5], sym_pts[6], sym_pts[7], sym_pts[0], sym_pts[1], sym_pts[2],
        sym_pts[3],
    ];
    write_tets_mesh(&sp, &swapped_pts, &sym_tets);
    commit_all(&srepo, "Swapped symmetric components");
    srepo.checkout("main", false, true).unwrap();
    let mut main_sym = sym_pts.clone();
    main_sym[0][0] -= 0.05;
    write_points_only(&sp, &main_sym);
    commit_all(&srepo, "Edit symmetric component");
    let srep = srepo.merge_v2("swap", Some("Eng"), "default").unwrap();
    assert!(srep.pending);
    let smm = srep.mesh_merge.unwrap();
    assert_eq!(smm.groups[0].outcome, "conflict");
}

#[test]
fn graph_preserving_rebase_replays_disjoint_mesh_edits() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let repo = mark_direct(tmp.path(), false);
    let (base_pts, tets) = build_strip(10, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &tets);
    commit_all(&repo, "Base");

    repo.branch_create("topic", None).unwrap();
    repo.checkout("topic", false, true).unwrap();
    let mut right_pts = base_pts.clone();
    right_pts[10][0] += 1.0 / 64.0;
    write_points_only(&mesh_path, &right_pts);
    commit_all(&repo, "Topic right edit");

    repo.branch_create("sub", None).unwrap();
    repo.checkout("sub", false, true).unwrap();
    fs::write(repo.root().join("sub.txt"), b"sub\n").unwrap();
    commit_all(&repo, "Sub note");

    repo.checkout("topic", false, true).unwrap();
    fs::write(repo.root().join("topic.txt"), b"topic\n").unwrap();
    commit_all(&repo, "Topic note");
    repo.merge_v2("sub", Some("Eng"), "default").unwrap();

    repo.checkout("main", false, true).unwrap();
    let mut left_pts = base_pts.clone();
    left_pts[0][0] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &left_pts);
    commit_all(&repo, "Main left edit");

    let res = repo
        .start_graph_rebase("main", None, Some("topic"))
        .unwrap();
    assert_eq!(res["status"], "complete");
    let v = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v.points.point(0)[0], left_pts[0][0]);
    assert_eq!(v.points.point(10)[0], right_pts[10][0]);
}
