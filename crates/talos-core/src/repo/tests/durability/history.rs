use super::*;

fn edited() -> Site {
    let site = Site::with_history(&[("a.txt", b"one\n"), ("data.bin", &noise(1, 90_000))]);
    site.stage(&[("a.txt", b"two\n"), ("sub/new.bin", &noise(2, 90_000))]);
    site.write("untracked.txt", b"mine");
    site
}

fn unchanged_or_recorded(before: &State, site: &Site, error: &TalosError, records: &[Record]) {
    let marked = completed(records, Event::WorkspaceMarked);
    assert_eq!(is_recorded(error), marked, "{error}");
    if !marked {
        site.recovered();
        assert_eq!(site.state(), *before);
    }
}

fn atomic(prepare: fn() -> Site, run: fn(&TalosRepo) -> Result<()>, done: fn(&Site) -> bool) {
    let template = prepare();
    let before = template.state();
    sweep(
        || template.copy(),
        |site| run(&site.repo()),
        |site, error, records| {
            unchanged_or_recorded(&before, site, error, records);
            let repo = site.recovered();
            assert_eq!(done(site), is_recorded(error));
            if !is_recorded(error) {
                run(&repo).unwrap();
            }
            assert!(done(site));
            site.recovered();
        },
    );
}

#[test]
fn r09_failed_add_preserves_staging_and_user_files() {
    atomic(
        || {
            let site = edited();
            site.write("a.txt", b"three\n");
            site.write("last.bin", &noise(7, 60_000));
            site
        },
        |repo| {
            repo.add(&["a.txt".into(), "last.bin".into()], &AddOptions::default())
                .map(drop)
        },
        |site| {
            let staged = site.repo().index.list_staging().unwrap();
            staged.iter().any(|row| row.path == "last.bin")
        },
    );
}

#[test]
fn r10_r11_r12_failed_commit_is_absent_or_fully_recorded() {
    atomic(
        edited,
        |repo| commit(repo, "second").map(drop),
        |site| {
            let repo = site.repo();
            let (_, snapshot) = repo.get_snapshot("HEAD").unwrap();
            let done = snapshot.message == "second";
            assert_eq!(rows(&repo, "snapshots").len(), 1 + usize::from(done));
            if done {
                assert_eq!(repo.read_snapshot_file("HEAD", "a.txt").unwrap(), b"two\n");
                assert!(repo.index.list_staging().unwrap().is_empty());
            }
            assert_eq!(
                fs::read(site.work().join("untracked.txt")).unwrap(),
                b"mine"
            );
            done
        },
    );
}

#[test]
fn r10_carried_receipt_failure_blocks_the_commit() {
    let site = edited();
    let repo = site.repo();
    let input = repo.ingest_bytes("in.bin", &noise(20, 5_000)).unwrap();
    let output = repo.ingest_bytes("out.bin", &noise(21, 5_000)).unwrap();
    let id = repo
        .record_derivation(&receipt(input.artifact_id, output.artifact_id))
        .unwrap();
    let before = site.state();
    let attempt = || {
        repo.commit(
            "receipt",
            None,
            ActorType::Human,
            vec![id],
            None,
            vec!["v1".into()],
        )
    };
    let receipt = repo.objects.object_path(&id);
    let (_, records) = failing(
        &site.base(),
        Event::ConfirmExisting,
        0,
        move |path| path == receipt,
        attempt,
    );
    for event in [Event::SnapshotIndexed, Event::HeadWritten] {
        assert!(!attempted(&records, event));
    }
    assert_eq!(site.state(), before);

    let tip = attempt().unwrap();
    let bytes = noise(21, 5_000);
    repo.gc_with_options(false, true, true, &[]).unwrap();
    assert_eq!(
        repo.read_artifact_bytes(&output.artifact_id).unwrap(),
        bytes
    );
    let layout = repo.load_layout(&output.content_hash).unwrap();
    fs::remove_file(repo.chunks.chunk_path(&layout.referenced_chunks()[0])).unwrap();
    repo.index.delete_ref("refs/tags/v1").unwrap();
    let derived = Snapshot {
        parents: vec![],
        ..repo.get_snapshot(&tip.to_hex()).unwrap().1
    };
    let orphan = repo.objects.put(&derived).unwrap();
    assert!(matches!(
        repo.branch_create("needs-output", Some(&orphan.to_hex())),
        Err(TalosError::ChunkNotFound(_))
    ));
}

#[test]
fn r10_clean_commit_confirms_names_before_the_snapshot_row() {
    let site = edited();
    let repo = site.repo();
    let staged = repo.index.list_staging().unwrap();
    let (_, records) = traced(&site.base(), || commit(&repo, "second"));
    assert_ordered(&records, &repo, Event::SnapshotIndexed);
    let indexed = records
        .iter()
        .position(|record| record.event == Event::SnapshotIndexed)
        .unwrap();
    for row in staged {
        let content = repo
            .get_artifact(&row.artifact_id.unwrap())
            .unwrap()
            .content_hash;
        for chunk in repo.load_layout(&content).unwrap().referenced_chunks() {
            let leaf = repo.chunks.chunk_path(&chunk).parent().unwrap().to_owned();
            assert!(records[..indexed].iter().any(|record| {
                record.event == Event::SyncDirectory
                    && record.path == leaf
                    && record.outcome == Outcome::Succeeded
            }));
        }
    }
}

#[test]
fn r11_recovery_leaves_independent_edits_alone() {
    let site = edited();
    let independent = site.work().join("notes.txt");
    let trace = Trace::install(&site.base());
    let target = independent.clone();
    trace.once(
        Event::HeadWritten,
        Action::After(std::sync::Arc::new(move || {
            fs::write(&target, b"written meanwhile").unwrap()
        })),
        |_| true,
    );
    trace.once(Event::WorkspaceMarked, Action::Fail(EIO), |_| true);
    assert_fault(&commit(&site.repo(), "second").unwrap_err());
    drop(trace);
    let repo = site.recovered();
    assert_eq!(fs::read(independent).unwrap(), b"written meanwhile");
    assert_eq!(repo.get_snapshot("HEAD").unwrap().1.message, "base");
}

#[test]
fn r13_stash_and_replay_keep_their_original_state() {
    atomic(
        || {
            let site = edited();
            site.repo().stash_push("saved", false).unwrap();
            site
        },
        |repo| repo.stash_apply(0, true, false),
        |site| site.repo().stash_list().unwrap().is_empty(),
    );
    atomic(
        || {
            let site = Site::with_history(&[("a.txt", b"one\n")]);
            site.repo().branch_create("side", None).unwrap();
            site.repo().checkout("side", false, false).unwrap();
            site.commit(&[("side.txt", b"side\n")], "side");
            site.repo().checkout("main", false, false).unwrap();
            site.commit(&[("main.txt", b"main\n")], "main");
            site
        },
        |repo| repo.merge("side", Some("Tester")).map(drop),
        |site| site.repo().get_snapshot("HEAD").unwrap().1.parents.len() == 2,
    );
}

#[test]
fn checkout_failure_keeps_the_previous_tree() {
    atomic(
        || {
            let site = Site::with_history(&[("a.txt", b"one\n")]);
            site.repo().branch_create("old", None).unwrap();
            site.commit(
                &[("a.txt", b"two\n"), ("dir/b.bin", &noise(3, 9_000))],
                "new",
            );
            site
        },
        |repo| repo.checkout("old", false, false).map(drop),
        |site| fs::read(site.work().join("a.txt")).unwrap() == b"one\n",
    );
}

#[test]
fn r14_adopting_an_unindexed_snapshot_confirms_its_graph() {
    let site = edited();
    failing(
        &site.base(),
        Event::SnapshotIndexed,
        0,
        |_| true,
        || commit(&site.repo(), "interrupted"),
    );
    let repo = site.recovered();
    let leftover = walkdir::WalkDir::new(repo.common_dir.join("store/objects"))
        .into_iter()
        .filter_map(|entry| Hash::from_hex(entry.ok()?.path().file_stem()?.to_str()?).ok())
        .find(|id| {
            repo.objects
                .get::<Snapshot>(id)
                .is_ok_and(|snapshot| snapshot.message == "interrupted")
        })
        .unwrap();
    assert!(!repo.index.has_snapshot(&leftover).unwrap());
    let name = leftover.to_hex();
    let create: [&dyn Fn() -> Result<Hash>; 2] =
        [&|| repo.branch_create("adopted", Some(&name)), &|| {
            repo.tag_create("adopted", Some(&name), None)
        }];
    let tree = repo.get_snapshot(&name).unwrap().1.tree_id;
    let refs = rows(&repo, "refs");
    for publish in create {
        let path = repo.objects.object_path(&tree);
        failing(
            &site.base(),
            Event::ConfirmExisting,
            0,
            move |candidate| candidate == path,
            publish,
        );
        assert_eq!(rows(&repo, "refs"), refs);
    }
    let layout = repo
        .load_layout(&Hash::of_bytes(&noise(2, 90_000)))
        .unwrap();
    let chunk = repo.chunks.chunk_path(&layout.referenced_chunks()[0]);
    let bytes = fs::read(&chunk).unwrap();
    fs::remove_file(&chunk).unwrap();
    for publish in create {
        assert!(matches!(publish(), Err(TalosError::ChunkNotFound(_))));
        assert_eq!(rows(&repo, "refs"), refs);
    }
    fs::write(&chunk, bytes).unwrap();
    for publish in create {
        assert_eq!(publish().unwrap(), leftover);
    }
}

#[test]
fn r18_failed_input_never_disturbs_published_history() {
    let site = edited();
    let expected = noise(1, 90_000);
    failing(
        &site.base(),
        Event::SyncDirectory,
        0,
        |path| within(path, "store/objects"),
        || site.repo().ingest_bytes("in.bin", &noise(30, 80_000)),
    );
    let repo = site.recovered();
    assert_eq!(
        repo.read_snapshot_file("HEAD", "data.bin").unwrap(),
        expected
    );
    repo.gc_with_options(false, true, true, &[]).unwrap();
    assert_eq!(
        repo.read_snapshot_file("HEAD", "data.bin").unwrap(),
        expected
    );
    let report = repo.ingest_bytes("in.bin", &noise(30, 80_000)).unwrap();
    assert_eq!(
        repo.read_artifact_bytes(&report.artifact_id).unwrap(),
        noise(30, 80_000)
    );
    site.recovered();
}
