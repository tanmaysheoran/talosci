use super::*;
use talos_core::polymesh::revision::GenerationEvidence;
use talos_core::polymesh::view::SemanticMeshView;

fn perturb_points(mesh: &mut MeshFiles, delta: f64) {
    let points = mesh.get_mut("points").unwrap();
    let start = points.windows(2).position(|bytes| bytes == b"\n(").unwrap() + 2;
    let coordinate = f64::from_le_bytes(points[start..start + 8].try_into().unwrap());
    points[start..start + 8].copy_from_slice(&(coordinate + delta).to_le_bytes());
}

#[test]
fn four_consecutive_deltas_and_points_only_after_remesh_stay_flat() {
    let temp = tempfile::tempdir().unwrap();
    TalosRepo::init(temp.path(), true).unwrap();
    let repo = configure(temp.path(), None);

    let r0 = make_mesh(CELLS, 0);
    write_mesh(&repo, &r0);
    assert_raw(&add_mesh(&repo));
    let s0 = commit(&repo, "R0 raw");
    let r0_points_hash = Hash::of_bytes(&r0["points"]);

    let mut revs = vec![(s0, r0)];
    for rev in 1..=4u32 {
        let m = make_mesh(CELLS, rev);
        write_mesh(&repo, &m);
        let reports = add_mesh(&repo);
        for rep in &reports {
            let name = rep.path.rsplit_once('/').unwrap().1;
            if DELTA_FILES.contains(&name) {
                assert_eq!(rep.encoding, ENCODING_POLYMESH_DELTA_V1, "rev {rev} {name}");
                let layout = repo.load_layout(&rep.content_hash).unwrap();
                let LayoutBody::PolyMeshDeltaV1 { base, .. } = layout.body else {
                    panic!("expected v1 delta");
                };
                assert_eq!(base[0].hash, r0_points_hash, "flat anchor rev {rev}");
            }
        }
        let sid = commit(&repo, &format!("R{rev}"));
        revs.push((sid, m));
    }

    let mut r5 = revs.last().unwrap().1.clone();
    perturb_points(&mut r5, 1.0 / 64.0);
    write_mesh(&repo, &r5);
    let pts_only = add_mesh(&repo);
    assert_eq!(pts_only.len(), 1);
    assert_eq!(pts_only[0].path, format!("{MESH}/points"));
    assert_eq!(pts_only[0].encoding, ENCODING_POLYMESH_DELTA_V1);
    let LayoutBody::PolyMeshDeltaV1 { base, .. } =
        repo.load_layout(&pts_only[0].content_hash).unwrap().body
    else {
        panic!("expected points delta");
    };
    assert_eq!(base.len(), 1);
    assert_eq!(base[0].hash, r0_points_hash);
    let s5 = commit(&repo, "R5 points only");
    revs.push((s5, r5));

    for (sid, expected) in &revs {
        without_workspace_mesh(&repo);
        repo.checkout(&sid.to_hex(), false, true).unwrap();
        assert_workspace(&repo, expected);
    }
}

#[test]
fn alias_copy_preserves_delta_layout_and_writes_zero_new_chunks() {
    let temp = tempfile::tempdir().unwrap();
    TalosRepo::init(temp.path(), true).unwrap();
    let repo = configure(temp.path(), None);

    let r0 = make_mesh(CELLS, 0);
    write_mesh(&repo, &r0);
    add_mesh(&repo);
    commit(&repo, "R0");

    let r1 = make_mesh(CELLS, 1);
    write_mesh(&repo, &r1);
    add_mesh(&repo);
    commit(&repo, "R1");

    let chunks_before: BTreeSet<_> = repo.chunks().list_all().unwrap().into_iter().collect();
    let alias_dir = repo.root().join("copy/constant/polyMesh");
    fs::create_dir_all(&alias_dir).unwrap();
    for (name, bytes) in &r1 {
        fs::write(alias_dir.join(name), bytes).unwrap();
    }
    let added = repo
        .add(&["copy/constant/polyMesh".into()], &AddOptions::default())
        .unwrap();
    assert_eq!(added.len(), r1.len());
    for rep in &added {
        let name = rep.path.rsplit_once('/').unwrap().1;
        if DELTA_FILES.contains(&name) {
            assert_eq!(rep.encoding, ENCODING_POLYMESH_DELTA_V1, "{name}");
        }
    }
    let chunks_after: BTreeSet<_> = repo.chunks().list_all().unwrap().into_iter().collect();
    assert_eq!(chunks_before, chunks_after);
}

#[test]
fn cross_clone_opposite_representations_push_and_read_identically() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let remote_url = format!("file://{}", remote.display());

    let raw_dir = temp.path().join("raw-clone");
    let mut raw_repo = TalosRepo::init(&raw_dir, true).unwrap();
    let delta_dir = temp.path().join("delta-clone");
    TalosRepo::init(&delta_dir, true).unwrap();
    let mut delta_repo = configure(&delta_dir, None);

    let r0 = make_mesh(CELLS, 0);
    let r1 = make_mesh(CELLS, 1);

    for repo in [&raw_repo, &delta_repo] {
        write_mesh(repo, &r0);
        add_mesh(repo);
        commit(repo, "R0");
        write_mesh(repo, &r1);
        add_mesh(repo);
        commit(repo, "R1");
    }

    assert_eq!(
        raw_repo
            .load_layout(&Hash::of_bytes(&r1["points"]))
            .unwrap()
            .encoding_name(),
        "raw-cdc"
    );
    assert_eq!(
        delta_repo
            .load_layout(&Hash::of_bytes(&r1["points"]))
            .unwrap()
            .encoding_name(),
        ENCODING_POLYMESH_DELTA_V1
    );

    let raw_entries: BTreeMap<_, _> = raw_repo
        .snapshot_tree("main")
        .unwrap()
        .entries
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let delta_entries: BTreeMap<_, _> = delta_repo
        .snapshot_tree("main")
        .unwrap()
        .entries
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let raw_rev = raw_repo
        .read_mesh_revision(&raw_entries, MESH, GenerationEvidence::default())
        .unwrap()
        .unwrap();
    let delta_rev = delta_repo
        .read_mesh_revision(&delta_entries, MESH, GenerationEvidence::default())
        .unwrap()
        .unwrap();
    assert_eq!(raw_rev.revision_digest, delta_rev.revision_digest);

    let mat_raw = temp.path().join("mat-raw");
    let mat_delta = temp.path().join("mat-delta");
    raw_repo
        .materialize_mesh_revision_readonly(&raw_rev, &mat_raw)
        .unwrap();
    delta_repo
        .materialize_mesh_revision_readonly(&delta_rev, &mat_delta)
        .unwrap();
    let v_raw = SemanticMeshView::open(&mat_raw).unwrap();
    let v_delta = SemanticMeshView::open(&mat_delta).unwrap();
    assert_eq!(v_raw.points.count(), v_delta.points.count());
    assert_eq!(v_raw.faces.face_count(), v_delta.faces.face_count());
    assert_eq!(v_raw.points.raw_triple(0), v_delta.points.raw_triple(0));

    raw_repo
        .remote_add("origin", &remote_url, None, None)
        .unwrap();
    delta_repo
        .remote_add("origin", &remote_url, None, None)
        .unwrap();
    raw_repo.push_local_remote("origin", None).unwrap();

    delta_repo.branch_create("from-delta", None).unwrap();
    delta_repo.checkout("from-delta", false, true).unwrap();
    let mut r2 = r1.clone();
    perturb_points(&mut r2, 0.0005);
    write_mesh(&delta_repo, &r2);
    add_mesh(&delta_repo);
    commit(&delta_repo, "R2 from delta");
    delta_repo
        .push_local_remote("origin", Some("from-delta"))
        .unwrap();

    let (fresh, _) =
        TalosRepo::clone_local_remote(&remote_url, temp.path().join("fresh"), "from-delta", false)
            .unwrap();
    assert_workspace(&fresh, &r2);
}

#[test]
fn corrupt_base_chunk_errors_instead_of_silent_raw_fallback() {
    let temp = tempfile::tempdir().unwrap();
    TalosRepo::init(temp.path(), true).unwrap();
    let repo = configure(temp.path(), None);

    let r0 = make_mesh(CELLS, 0);
    write_mesh(&repo, &r0);
    add_mesh(&repo);
    commit(&repo, "R0");

    let pts_layout = repo.load_layout(&Hash::of_bytes(&r0["points"])).unwrap();
    let base_chunk = pts_layout.referenced_chunks()[0];
    fs::write(repo.chunks().chunk_path(&base_chunk), b"corrupt-frame").unwrap();

    let mut r1 = r0.clone();
    perturb_points(&mut r1, 0.001);
    write_mesh(&repo, &r1);
    assert!(repo.add(&[MESH.into()], &AddOptions::default()).is_err());
}
