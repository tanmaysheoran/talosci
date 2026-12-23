use super::remotes::{head, lease, push, remote, rewritten, site};
use super::*;
use crate::index::TagInfo;
use crate::remote::{object_key, LocalFsRemote, RemoteBackend};
use crate::repo::TALOS_DIR;

#[test]
fn retry_must_confirm_the_project_directory_before_initialization() {
    let parent = tempfile::tempdir().unwrap();
    let work = parent.path().join("work");
    let trace = Trace::install(parent.path());
    let target = parent.path().to_path_buf();
    trace.always(Event::SyncDirectory, Action::Fail(EIO), move |path| {
        path == target
    });
    for _ in 0..2 {
        assert!(TalosRepo::init(&work, true).is_err());
        assert!(work.is_dir());
        assert!(!work.join(TALOS_DIR).exists());
    }
    trace.clear_rules();
    TalosRepo::init(&work, true).unwrap();
}

#[test]
fn remote_retry_propagates_a_denied_directory_open() {
    let site = site();
    let trace = Trace::install(&site.base());
    let parent = site.base();
    trace.always(Event::OpenDirectory, Action::Fail(13), move |path| {
        path == parent
    });
    for _ in 0..2 {
        assert!(push(&site).is_err());
        assert!(!site
            .base()
            .join("remote")
            .join(super::remotes::REF)
            .exists());
    }
    trace.clear_rules();
    push(&site).unwrap();
}

#[test]
fn corrupt_chunks_block_staging_commit_and_branch_publication() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    let original = head(&site);
    site.stage(&[("a.txt", b"two\n")]);
    let repo = site.repo();
    let entry = repo.staged_entries().unwrap()["a.txt"].clone();
    let content = repo.get_artifact(&entry.artifact_id).unwrap().content_hash;
    let chunk = repo.load_layout(&content).unwrap().referenced_chunks()[0];
    let file = repo.chunks.chunk_path(&chunk);
    let raw = fs::read(&file).unwrap();
    let tree = Tree::new(vec![entry.clone()]);
    let snap = Snapshot {
        tree_id: repo.objects.put(&tree).unwrap(),
        parents: vec![original],
        ..repo.get_snapshot("HEAD").unwrap().1
    };
    let target = repo.objects.put(&snap).unwrap();
    fs::write(&file, b"corrupt").unwrap();
    assert!(repo.stage_entry("other.txt", Some(&entry)).is_err());
    assert!(commit(&repo, "bad").is_err());
    assert!(repo.compare_and_swap_branch("new", None, &target).is_err());
    assert_eq!(repo.get_ref("refs/heads/new").unwrap(), None);
    assert_eq!(head(&site), original);
    assert_eq!(repo.index.list_staging().unwrap().len(), 1);
    fs::write(file, raw).unwrap();
    commit(&repo, "recovered").unwrap();
}

#[test]
fn initialization_syncs_its_directory_after_the_last_file_exists() {
    let dir = tempfile::tempdir().unwrap();
    let site = Site::owned(dir);
    let work = site.work();
    fs::create_dir(&work).unwrap();
    let work = work.canonicalize().unwrap();
    let control = work.join(TALOS_DIR);
    let audit = control.join(AUDIT_FILE);
    assert!(synced_while(
        &site,
        &control,
        move || audit.exists(),
        |_| {
            TalosRepo::init(&work, true).unwrap();
        }
    ));
}

#[test]
fn linked_worktree_retries_the_destination_barrier_before_registration() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    let repo = site.repo();
    let destination = site.base().join("linked");
    let trace = Trace::install(&site.base());
    let parent = site.base();
    trace.always(Event::SyncDirectory, Action::Fail(EIO), move |path| {
        path == parent
    });
    for _ in 0..2 {
        let add = repo.worktree_add(&destination, "HEAD", true, false);
        assert!(add.is_err());
        assert!(destination.is_dir());
        assert!(repo.index.worktree_rows().unwrap().is_empty());
    }
    trace.clear_rules();
    repo.worktree_add(&destination, "HEAD", true, false)
        .unwrap();
}

#[test]
fn linked_worktree_is_named_on_disk_before_it_is_registered() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    site.repo().branch_create("side", None).unwrap();
    let linked = site.base().canonicalize().unwrap().join("linked");
    let head = linked.join(TALOS_DIR).join(HEAD_FILE);
    let index = site.work().join(TALOS_DIR).join(INDEX_FILE);
    let unregistered = move || {
        let index = rusqlite::Connection::open(&index).unwrap();
        let count = "SELECT COUNT(*) FROM linked_worktrees";
        let rows: i64 = index.query_row(count, [], |row| row.get(0)).unwrap();
        rows == 0
    };
    assert!(synced_while(
        &site,
        &linked,
        move || head.exists() && unregistered(),
        |_| {
            site.repo()
                .worktree_add(&linked, "side", false, false)
                .unwrap();
        }
    ));
}

#[test]
fn a_new_remote_handle_establishes_its_root_before_moving_a_ref() {
    let site = site();
    push(&site).unwrap();
    let tip = head(&site);
    let store = LocalFsRemote::open(site.base().join("remote"));
    let (_, records) = traced(&site.base(), || {
        store.compare_and_swap_ref("refs/heads/copy", None, &tip, None)
    });
    assert!(synced_before(&records, &site.base(), Event::RefPublished));
}

#[test]
fn displaced_history_is_durable_before_the_ref_moves() {
    let site = rewritten();
    let root = site.base().join("remote");
    let (_, records) = traced(&site.base(), || lease(&site));
    let recovery = records
        .iter()
        .find(|record| record.event == Event::Install && within(&record.path, "recovery"))
        .unwrap();
    check_durable(&records, &root, &recovery.path, |record| {
        record.event == Event::RefPublished
    })
    .unwrap();
}

#[test]
fn single_key_confirmation_verifies_the_stored_object() {
    let site = site();
    push(&site).unwrap();
    let store = remote(&site);
    let key = object_key(&head(&site));
    store.confirm_for_publication(&key).unwrap();
    fs::write(store.root().join(&key), b"{}").unwrap();
    assert!(store.confirm_for_publication(&key).is_err());
    fs::remove_file(store.root().join(&key)).unwrap();
    assert!(store.confirm_for_publication(&key).is_err());
}

#[test]
fn an_adopted_layout_is_confirmed_before_it_is_staged() {
    let bytes = noise(4, 90_000);
    let site = Site::with_history(&[("a.bin", &bytes)]);
    site.write("copy.bin", &bytes);
    let repo = site.repo();
    let row = repo
        .index
        .get_layout(&Hash::of_bytes(&bytes))
        .unwrap()
        .unwrap();
    let add = || repo.add(&["copy.bin".into()], &AddOptions::default());
    refuses_unconfirmed(&site, repo.objects.object_path(&row.layout_id), add);
    assert!(repo.index.list_staging().unwrap().is_empty());
    add().unwrap();
}

type Publish = fn(&TalosRepo, &Hash, &Hash) -> Result<()>;

#[test]
fn every_entry_point_confirms_a_graph_that_no_reference_names_yet() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    site.repo().branch_create("side", None).unwrap();
    let base = head(&site);
    let ahead = site.copy();
    let tip = ahead.commit(&[("a.txt", b"two\n")], "next");
    let source = ahead.repo();
    let inventory = source.collect_sync_inventory("HEAD").unwrap();
    for (kind, ids) in [
        ("chunk", &inventory.chunks),
        ("layout", &inventory.layouts),
        ("object", &inventory.objects),
    ] {
        for id in ids {
            let raw = source.export_raw_blob(kind, id).unwrap();
            site.repo().import_raw_blob(kind, id, &raw).unwrap();
        }
    }
    let tree = source.get_snapshot("HEAD").unwrap().1.tree_id;
    let entry_points: [(&str, Publish); 13] = [
        ("branch", |repo, _, tip| repo.set_branch_ref("new", tip)),
        ("tracking", |repo, _, tip| {
            repo.set_remote_ref("origin", "main", tip)
        }),
        ("client tracking", |repo, _, tip| {
            repo.record_remote_ref("origin", "main", None, tip)
                .map(drop)
        }),
        ("branch update", |repo, base, tip| {
            repo.compare_and_swap_branch("side", Some(base), tip)
                .map(drop)
        }),
        ("leased branch", |repo, base, tip| {
            repo.compare_and_swap_branch_with_lease("side", base, tip, "Tester")
                .map(drop)
        }),
        ("imported tag", |repo, _, tip| {
            repo.import_remote_tag(&TagInfo {
                name: "v1".into(),
                target: *tip,
                annotation: None,
            })
        }),
        ("other branch", |repo, _, tip| {
            repo.integrate_fast_forward("side", *tip, false).map(drop)
        }),
        ("current branch", |repo, _, tip| {
            repo.integrate_fast_forward("main", *tip, false).map(drop)
        }),
        ("new branch", |repo, _, tip| {
            repo.branch_create("new", Some(&tip.to_hex())).map(drop)
        }),
        ("new tag", |repo, _, tip| {
            repo.tag_create("v1", Some(&tip.to_hex()), None).map(drop)
        }),
        ("checkout", |repo, _, tip| {
            repo.checkout(&tip.to_hex(), false, false).map(drop)
        }),
        ("reset", |repo, _, tip| {
            repo.reset(&tip.to_hex(), "hard").map(drop)
        }),
        ("restore", |repo, _, tip| {
            repo.restore(&["a.txt".into()], Some(&tip.to_hex()), true)
        }),
    ];
    for (name, publish) in entry_points {
        let site = site.copy();
        let before = site.state();
        let object = site.repo().objects.object_path(&tree);
        refuses_unconfirmed(&site, object, || publish(&site.repo(), &base, &tip));
        site.recovered();
        assert_eq!(site.state(), before, "{name}");
        publish(&site.repo(), &base, &tip).unwrap();
        assert_ne!(site.state(), before, "{name}");
    }
}

#[test]
fn imported_records_are_confirmed_before_they_are_indexed() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    let repo = site.repo();
    let artifact = repo.entries(Some(head(&site))).unwrap()["a.txt"].artifact_id;
    let derivation = repo.objects.put(&receipt(artifact, artifact)).unwrap();
    let snapshot = Snapshot {
        message: "imported".into(),
        ..repo.get_snapshot("HEAD").unwrap().1
    };
    let snapshot = repo.objects.put(&snapshot).unwrap();
    let before = site.state();
    let index: [(Hash, &dyn Fn() -> Result<()>); 2] = [
        (snapshot, &|| repo.index_imported_snapshot(&snapshot)),
        (derivation, &|| repo.index_imported_derivation(&derivation)),
    ];
    for (id, run) in index {
        refuses_unconfirmed(&site, repo.objects.object_path(&id), run);
        assert_eq!(site.state(), before);
    }
    for (_, run) in index {
        run().unwrap();
    }
    assert_ne!(site.state(), before);
}

#[test]
fn stashed_trees_are_confirmed_before_they_are_recorded_or_applied() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    site.stage(&[("a.txt", b"two\n")]);
    let template = site.copy();
    let push = |site: &Site| site.repo().stash_push("saved", false).map(drop);
    push(&site).unwrap();
    let saved = serde_json::to_value(&site.repo().stash_list().unwrap()[0]).unwrap();
    let staged = saved["staged"].as_str().unwrap();
    let tree = site.repo().get_snapshot(staged).unwrap().1.tree_id;
    let artifact = site.repo().objects.get::<Tree>(&tree).unwrap().entries[0].artifact_id;

    let before = template.state();
    for id in [tree, artifact] {
        let object = template.repo().objects.object_path(&id);
        refuses_unconfirmed(&template, object, || push(&template));
        template.recovered();
        assert_eq!(template.state(), before);
    }

    let before = site.state();
    let object = site.repo().objects.object_path(&tree);
    let apply = || site.repo().stash_apply(0, true, true);
    refuses_unconfirmed(&site, object, apply);
    site.recovered();
    assert_eq!(site.state(), before);
    apply().unwrap();
}
