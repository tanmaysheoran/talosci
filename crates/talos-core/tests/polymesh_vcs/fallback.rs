use super::*;

#[test]
fn same_tick_zone_rewrite_is_not_skipped_on_raw_fallback() {
    let temp = tempfile::tempdir().unwrap();
    TalosRepo::init(temp.path(), true).unwrap();
    let repo = configure(temp.path(), None);
    let zone = format!("{MESH}/cellZones");
    let path = repo.root().join(&zone);
    write_mesh(&repo, &make_mesh(12, 0));
    let modified = path.metadata().unwrap().modified().unwrap();
    add_mesh(&repo);
    commit(&repo, "Base");

    let target = make_mesh(12, 1);
    fs::write(&path, &target["cellZones"]).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(repo.status().unwrap().modified, [zone.as_str()]);
    let added = add_mesh(&repo);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].path, zone);
    assert_eq!(added[0].content_hash, Hash::of_bytes(&target["cellZones"]));
}

#[test]
fn full_selection_with_only_point_motion_emits_one_delta() {
    let temp = tempfile::tempdir().unwrap();
    TalosRepo::init(temp.path(), true).unwrap();
    let repo = configure(temp.path(), None);
    let mut mesh = make_mesh(CELLS, 0);
    write_mesh(&repo, &mesh);
    assert_raw(&add_mesh(&repo));
    commit(&repo, "Raw base");

    let points = mesh.get_mut("points").unwrap();
    let start = points.windows(2).position(|bytes| bytes == b"\n(").unwrap() + 2;
    let coordinate = f64::from_le_bytes(points[start..start + 8].try_into().unwrap());
    points[start..start + 8].copy_from_slice(&(coordinate + 0.00001).to_le_bytes());
    write_mesh(&repo, &mesh);
    let added = add_mesh(&repo);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].path, format!("{MESH}/points"));
    assert_eq!(added[0].encoding, ENCODING_POLYMESH_DELTA_V1);
    commit(&repo, "Point motion");
    without_workspace_mesh(&repo);
    repo.checkout("main", false, true).unwrap();
    assert_workspace(&repo, &mesh);
}

#[test]
fn partial_ignored_locked_malformed_disabled_forced_and_no_gain_add_fall_back() {
    for case in [
        "partial",
        "missing",
        "ignored",
        "locked",
        "malformed",
        "unsupported",
        "disabled",
        "forced",
        "cost",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let repo = TalosRepo::init(temp.path(), true).unwrap();
        let cells = if case == "cost" { 12 } else { CELLS };
        let base = make_mesh(cells, 0);
        write_mesh(&repo, &base);
        assert_raw(&add_mesh(&repo));
        commit(&repo, "Raw base");
        let repo = if case == "disabled" {
            repo
        } else {
            drop(repo);
            configure(temp.path(), None)
        };
        let mut target = make_mesh(cells, 1);
        if case == "malformed" {
            target.insert("faces", b"truncated or invalid".to_vec());
        }
        if case == "unsupported" {
            target.insert(
                "points",
                b"FoamFile { format ascii; class vectorField; object points; }\n2((0 0 0)(1 0 0))"
                    .to_vec(),
            );
        }
        if case == "ignored" {
            fs::write(
                temp.path().join(".talosignore"),
                format!("{MESH}/boundary\n"),
            )
            .unwrap();
        }
        if case == "missing" {
            target.remove("boundary");
            fs::remove_file(temp.path().join(MESH).join("boundary")).unwrap();
        }
        if case == "locked" {
            repo.lock(
                &format!("{MESH}/boundary"),
                Some("somebody else"),
                "Fixture",
            )
            .unwrap();
        }
        write_mesh(&repo, &target);
        let selection = if case == "partial" {
            format!("{MESH}/points")
        } else {
            MESH.into()
        };
        let opts = AddOptions {
            force_raw_cdc: case == "forced",
            ..AddOptions::default()
        };
        let result = repo.add(&[selection], &opts);
        let mut expected_chunks: BTreeSet<_> = base
            .values()
            .flat_map(|bytes| {
                talos_core::cas::chunk_ranges(bytes)
                    .into_iter()
                    .map(|slice| Hash::of_bytes(&bytes[slice.offset..slice.offset + slice.length]))
            })
            .collect();
        if case == "locked" {
            assert!(matches!(
                result,
                Err(talos_core::error::TalosError::PathLocked { .. })
            ));
            assert!(repo.status().unwrap().staged.is_empty());
        } else {
            let added = result.unwrap();
            assert_raw(&added);
            assert_eq!(
                added.len(),
                match case {
                    "partial" => 1,
                    "ignored" | "missing" => 5,
                    _ => 6,
                },
                "{case}"
            );
            for report in added {
                let layout = repo.load_layout(&report.content_hash).unwrap();
                expected_chunks.extend(layout.referenced_chunks());
            }
        }
        assert_eq!(
            repo.chunks()
                .list_all()
                .unwrap()
                .into_iter()
                .collect::<BTreeSet<_>>(),
            expected_chunks,
            "{case}"
        );
    }
}

#[test]
fn malformed_layout_metadata_is_rejected_before_import() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), true).unwrap();
    let hash = Hash::of_bytes(b"file");
    let stream = serde_json::json!({"chunk_count": 1, "size": 4, "hash": hash});
    let chunk = serde_json::json!({"hash": hash, "size": 4, "offset": 0});
    let valid = serde_json::json!({
        "type":"layout", "schema_version":1, "encoding":"polymesh-delta-v1",
        "content_hash":hash, "size_bytes":4, "role":"points",
        "base":[stream.clone()], "patch":stream, "chunks":[chunk.clone(), chunk],
    });
    let parsed: Layout = serde_json::from_value(valid.clone()).unwrap();
    assert!(matches!(parsed.body, LayoutBody::PolyMeshDeltaV1 { .. }));
    for (pointer, wrong) in [
        ("/role", serde_json::json!("../file")),
        ("/schema_version", serde_json::json!(2)),
        ("/base", serde_json::json!([])),
        ("/base/0/chunk_count", serde_json::json!(u32::MAX)),
        ("/chunks/0/offset", serde_json::json!(1)),
        ("/chunks/1/size", serde_json::json!(u64::MAX)),
        ("/patch/size", serde_json::json!(3)),
    ] {
        let mut damaged = valid.clone();
        *damaged.pointer_mut(pointer).unwrap() = wrong;
        assert!(
            repo.import_raw_blob("layout", &hash, &serde_json::to_vec(&damaged).unwrap())
                .is_err(),
            "{pointer}"
        );
        assert!(!repo.has_raw_blob("layout", &hash).unwrap());
    }
}
