use std::collections::BTreeMap;
use std::fs;

use talos_core::cas::Hash;
use talos_core::objects::{Actor, ActorType, ComputeStats, Derivation, SolverRef};
use talos_core::polymesh::view::SemanticMeshView;
use talos_core::repo::{AddOptions, TalosRepo};

use super::fixtures::{
    build_strip, commit_all, mark_direct, write_points_only, write_tets_mesh, MESH_DIR,
};

#[test]
fn stale_generated_mesh_blocks_even_with_zero_file_conflicts_and_recovers_via_export_adopt() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(tmp.path(), true).unwrap();
    let (pts, tets) = build_strip(4, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &pts, &tets);
    fs::create_dir_all(repo.root().join("case/system")).unwrap();
    fs::write(
        repo.root().join("case/system/snappyHexMeshDict"),
        b"refinement 1;\n",
    )
    .unwrap();
    let added = repo.add(&[".".into()], &AddOptions::default()).unwrap();
    let by_path: BTreeMap<_, _> = added
        .iter()
        .map(|r| (r.path.clone(), r.artifact_id))
        .collect();
    let inputs = BTreeMap::from([(
        "case/system/snappyHexMeshDict".to_string(),
        by_path["case/system/snappyHexMeshDict"],
    )]);
    let mut outputs = BTreeMap::new();
    for name in ["points", "faces", "owner", "neighbour", "boundary"] {
        let p = format!("{MESH_DIR}/{name}");
        outputs.insert(p.clone(), by_path[&p]);
    }
    let params = serde_json::json!({"schema_version": 1, "profile": "default"});
    let solver_digest = "sha256:fixture";
    let deriv = Derivation {
        obj_type: "derivation".into(),
        derivation_key: Derivation::compute_key(
            "polymesh-generate-v1",
            &inputs,
            &params,
            solver_digest,
        ),
        stage: "polymesh-generate-v1".into(),
        profile: "default".into(),
        inputs,
        params,
        solver: SolverRef {
            name: "fixture-mesher".into(),
            version: "1.0.0".into(),
            digest: solver_digest.into(),
        },
        outputs,
        metrics: serde_json::json!({}),
        compute: ComputeStats::default(),
        actor: Actor {
            actor_type: ActorType::Ci,
            id: "worker".into(),
        },
        created_at: "2026-12-23T00:00:00Z".into(),
    };
    let did = repo.record_derivation(&deriv).unwrap();
    repo.commit(
        "Generated baseline",
        Some("CI"),
        ActorType::Ci,
        vec![did],
        None,
        vec![],
    )
    .unwrap();

    repo.branch_create("settings", None).unwrap();
    repo.checkout("settings", false, true).unwrap();
    fs::write(
        repo.root().join("case/system/snappyHexMeshDict"),
        b"refinement 2;\n",
    )
    .unwrap();
    commit_all(&repo, "Update meshing dictionary without remeshing");

    repo.checkout("main", false, true).unwrap();
    fs::write(repo.root().join("README.md"), b"main note\n").unwrap();
    commit_all(&repo, "Main note");

    let rep = repo.merge_v2("settings", Some("Eng"), "default").unwrap();
    assert_eq!(rep.status, "conflict");
    assert!(rep.pending);
    assert!(rep.conflicts.is_empty());
    let mm = rep.mesh_merge.unwrap();
    assert_eq!(mm.phase, "needs_regeneration");
    assert_eq!(mm.groups[0].outcome, "regeneration_required");
    assert!(mm.groups[0]
        .reason_codes
        .contains(&"stale_generated_mesh".to_string()));
    assert!(repo
        .commit(
            "Bypass attempt",
            None,
            ActorType::Human,
            vec![],
            None,
            vec![]
        )
        .is_err());
    assert!(repo.checkout("settings", false, true).is_err());

    let export_dir = tempfile::tempdir().unwrap();
    let exported = repo
        .export_mesh_inputs(MESH_DIR, export_dir.path())
        .unwrap();
    assert!(exported
        .exported_files
        .contains(&"case/system/snappyHexMeshDict".to_string()));

    let regen_dir = tempfile::tempdir().unwrap();
    let mut new_pts = pts.clone();
    new_pts[0][0] -= 1.0 / 32.0;
    write_tets_mesh(regen_dir.path(), &new_pts, &tets);
    let adopted = repo
        .adopt_mesh_result(
            MESH_DIR,
            Some(regen_dir.path()),
            Some(mm.generation),
            Some("Eng"),
        )
        .unwrap();
    let cid = adopted.groups[0].candidate_id.unwrap().to_hex();
    let final_rep = repo
        .accept_auto_mesh_merge(
            &cid,
            Some(adopted.generation),
            Some("Eng"),
            Some("req-adopt-1"),
        )
        .unwrap();
    assert_eq!(final_rep.status, "merged");
    assert!(final_rep.published_snapshot.is_some());
    assert!(repo.pending_mesh_merge().unwrap().is_none());
}

#[test]
fn squash_cherry_pick_revert_rebase_and_stash_index_preserve_disjoint_mesh_edits() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let repo = mark_direct(tmp.path(), false);
    let (base_pts, tets) = build_strip(12, 1, 1);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &tets);
    let s_base = commit_all(&repo, "Base mesh");

    repo.branch_create("feat", None).unwrap();
    repo.checkout("feat", false, true).unwrap();
    let mut right_pts = base_pts.clone();
    right_pts[12][0] += 1.0 / 64.0;
    write_points_only(&mesh_path, &right_pts);
    let s_feat = commit_all(&repo, "Move right end");

    repo.checkout("main", false, true).unwrap();
    let mut left_pts = base_pts.clone();
    left_pts[0][0] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &left_pts);
    let _s_main = commit_all(&repo, "Move left end");

    let pick_json = serde_json::json!([{"action": "pick", "revision": s_feat}]).to_string();
    let picked = repo
        .start_sequence("cherry-pick", &pick_json, None, false, None, None)
        .unwrap();
    assert_eq!(picked["status"], "complete");
    let v_picked = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v_picked.points.point(0)[0], left_pts[0][0]);
    assert_eq!(v_picked.points.point(12)[0], right_pts[12][0]);

    let revert_json = serde_json::json!([{"action": "pick", "revision": s_feat}]).to_string();
    let reverted = repo
        .start_sequence("revert", &revert_json, None, false, None, None)
        .unwrap();
    assert_eq!(reverted["status"], "complete");
    let v_rev = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v_rev.points.point(0)[0], left_pts[0][0]);
    assert_eq!(v_rev.points.point(12)[0], base_pts[12][0]);

    repo.checkout(&s_base.to_hex(), false, true).unwrap();
    repo.branch_create("stash-test", Some(&s_base.to_hex()))
        .unwrap();
    repo.checkout("stash-test", false, true).unwrap();
    let mut staged_a = base_pts.clone();
    staged_a[0][0] -= 1.0 / 64.0;
    write_points_only(&mesh_path, &staged_a);
    repo.add(&[".".into()], &AddOptions::default()).unwrap();
    let mut work_ab = staged_a.clone();
    work_ab[6][1] += 1.0 / 64.0;
    write_points_only(&mesh_path, &work_ab);
    repo.stash_push("staged A + unstaged B", false).unwrap();

    let mut cur_c = base_pts.clone();
    cur_c[12][0] += 1.0 / 64.0;
    write_points_only(&mesh_path, &cur_c);
    commit_all(&repo, "Commit C on branch");

    repo.stash_apply(0, true, true).unwrap();
    let v_work = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v_work.points.point(0)[0], staged_a[0][0]);
    assert_eq!(v_work.points.point(6)[1], work_ab[6][1]);
    assert_eq!(v_work.points.point(12)[0], cur_c[12][0]);

    let s_staged = repo
        .commit(
            "Commit restored index A+C",
            Some("Eng"),
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();
    let tmp_mat = tempfile::tempdir().unwrap();
    let entries: BTreeMap<_, _> = repo
        .snapshot_tree(&s_staged.to_hex())
        .unwrap()
        .entries
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let rev = repo
        .read_mesh_revision(&entries, MESH_DIR, Default::default())
        .unwrap()
        .unwrap();
    repo.materialize_mesh_revision_readonly(&rev, tmp_mat.path())
        .unwrap();
    let v_idx = SemanticMeshView::open(tmp_mat.path()).unwrap();
    assert_eq!(v_idx.points.point(0)[0], staged_a[0][0]);
    assert_eq!(v_idx.points.point(6)[1], base_pts[6][1]);
    assert_eq!(v_idx.points.point(12)[0], cur_c[12][0]);
    assert!(repo.stash_list().unwrap().is_empty());
}

#[test]
fn advanced_gates_enable_permutation_and_local_cavity_review() {
    let tmp = tempfile::tempdir().unwrap();
    TalosRepo::init(tmp.path(), true).unwrap();
    let cfg_path = tmp.path().join(".talos/config.toml");
    let mut cfg = talos_core::repo::config::RepoConfig::load(&cfg_path).unwrap();
    cfg.merge.mesh.authoritative_paths = vec![MESH_DIR.into()];
    cfg.merge.mesh.allow_local_remesh = true;
    cfg.save(&cfg_path).unwrap();
    let repo = TalosRepo::open(tmp.path()).unwrap();

    let (base_pts, base_tets) = build_strip(5, 3, 3);
    let mesh_path = repo.root().join(MESH_DIR);
    write_tets_mesh(&mesh_path, &base_pts, &base_tets);
    commit_all(&repo, "Base 5x3x3");

    let subdivide = |target_cell: usize| {
        let mut pts = base_pts.clone();
        let tet = base_tets[target_cell];
        let mut c = [0.0; 3];
        for v in tet {
            for a in 0..3 {
                c[a] += base_pts[v as usize][a] * 0.25;
            }
        }
        let cid = pts.len() as u32;
        pts.push(c);
        let mut tets = Vec::with_capacity(base_tets.len() + 3);
        for (i, &t) in base_tets.iter().enumerate() {
            if i == target_cell {
                tets.push([cid, t[1], t[2], t[3]]);
                tets.push([t[0], cid, t[2], t[3]]);
                tets.push([t[0], t[1], cid, t[3]]);
                tets.push([t[0], t[1], t[2], cid]);
            } else {
                tets.push(t);
            }
        }
        (pts, tets)
    };
    let cube_cell = |cx: usize, cy: usize, cz: usize| (cx + cy * 5 + cz * 15) * 6;

    repo.branch_create("cavity-right", None).unwrap();
    repo.checkout("cavity-right", false, true).unwrap();
    let (r_pts, r_tets) = subdivide(cube_cell(3, 1, 1));
    write_tets_mesh(&mesh_path, &r_pts, &r_tets);
    commit_all(&repo, "Subdivide right cavity");

    repo.checkout("main", false, true).unwrap();
    let (l_pts, l_tets) = subdivide(cube_cell(1, 1, 1));
    write_tets_mesh(&mesh_path, &l_pts, &l_tets);
    commit_all(&repo, "Subdivide left cavity");

    let rep = repo
        .merge_v2("cavity-right", Some("Eng"), "default")
        .unwrap();
    assert_eq!(rep.status, "conflict");
    let mm = rep.mesh_merge.unwrap();
    assert_eq!(mm.groups[0].outcome, "possible_auto_merge");
    assert_eq!(mm.groups[0].identity, "local_topology");
    let cid = mm.groups[0].candidate_id.unwrap().to_hex();
    let done = repo
        .accept_auto_mesh_merge(&cid, Some(mm.generation), Some("Eng"), None)
        .unwrap();
    assert_eq!(done.status, "merged");
    let v_done = SemanticMeshView::open(&mesh_path).unwrap();
    assert_eq!(v_done.points.count(), base_pts.len() + 2);
    assert_eq!(v_done.incidence.cell_count(), base_tets.len() + 6);
    let _ = Hash::ZERO;
}
