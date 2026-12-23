use super::*;
use crate::repo::config::RemoteSpec;

fn remote_site(files: &[(&str, &[u8])]) -> Site {
    let site = Site::new();
    connect(&mut site.repo(), &site.base().join("remote"));
    site.commit(files, "base");
    site.repo()
        .push_local_remote("origin", Some("main"))
        .unwrap();
    fs::create_dir(site.base().join("receiver")).unwrap();
    let mut receiver = TalosRepo::init(site.base().join("receiver"), true).unwrap();
    connect(&mut receiver, &site.base().join("remote"));
    site
}

pub(super) fn connect(repo: &mut TalosRepo, remote: &Path) -> RemoteSpec {
    repo.remote_add(
        "origin",
        &format!("file://{}", remote.display()),
        None,
        None,
    )
    .unwrap()
}

pub(super) fn receiver(site: &Site) -> TalosRepo {
    TalosRepo::open(site.base().join("receiver")).unwrap()
}

fn tracking(repo: &TalosRepo) -> Option<Hash> {
    repo.get_ref("refs/remotes/origin/main").unwrap()
}

pub(super) fn healthy(repo: &TalosRepo) {
    drop(repo.write_lock().unwrap());
    assert_explained(repo);
}

fn sources() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("a.txt", b"one\n".to_vec()),
        ("data.bin", noise(1, 90_000)),
        ("other.bin", noise(2, 90_000)),
    ]
}

pub(super) fn populated() -> Site {
    let files = sources();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(path, bytes)| (*path, &bytes[..]))
        .collect();
    remote_site(&files)
}

fn holds_everything(repo: &TalosRepo, revision: &str) {
    for (path, bytes) in sources() {
        assert_eq!(repo.read_snapshot_file(revision, path).unwrap(), bytes);
    }
}

#[test]
fn t01_fetch_failure_keeps_the_tracking_ref_and_retry_confirms_reused_keys() {
    sweep(
        populated,
        |site| {
            receiver(site)
                .fetch_local_remote("origin", Some("main"), false)
                .map(drop)
        },
        |site, _, records| {
            let repo = receiver(site);
            let recorded = attempted(records, Event::TrackingUpdated);
            assert_eq!(tracking(&repo).is_some(), recorded);
            healthy(&repo);
            repo.fetch_local_remote("origin", Some("main"), false)
                .unwrap();
            holds_everything(&repo, "refs/remotes/origin/main");
        },
    );

    let site = populated();
    let repo = receiver(&site);
    let fetch = || repo.fetch_local_remote("origin", Some("main"), false);
    failing(&site.base(), Event::TrackingUpdated, 0, |_| true, fetch);
    drop(repo.write_lock().unwrap());
    for area in [
        "receiver/.talos/store/chunks",
        "receiver/.talos/store/objects",
    ] {
        let (_, records) = failing(
            &site.base(),
            Event::ConfirmExisting,
            0,
            move |path| within(path, area),
            fetch,
        );
        assert!(!attempted(&records, Event::Install));
        assert!(!attempted(&records, Event::TrackingUpdated));
    }
    let (report, records) = traced(&site.base(), fetch);
    assert_eq!(report.chunks_transferred, 0);
    assert!(completed(&records, Event::ConfirmExisting));
    healthy(&repo);
}

#[test]
fn t02_shared_chunk_is_required_by_its_eager_use() {
    let shared = noise(3, 50_000);
    let site = remote_site(&[("eager.bin", &shared)]);
    for (path, bytes) in [
        ("lazy.bin", noise(4, 50_000)),
        ("shared.bin", shared.clone()),
    ] {
        site.write(path, &bytes);
        let lazy = AddOptions {
            lazy: true,
            ..AddOptions::default()
        };
        site.repo().add(&[path.into()], &lazy).unwrap();
    }
    commit(&site.repo(), "lazy").unwrap();
    site.repo()
        .push_local_remote("origin", Some("main"))
        .unwrap();
    let repo = receiver(&site);
    let report = repo
        .fetch_local_remote("origin", Some("main"), true)
        .unwrap();
    assert!(report.lazy_chunks_deferred > 0);
    let tip = "refs/remotes/origin/main";
    assert_eq!(repo.read_snapshot_file(tip, "eager.bin").unwrap(), shared);
    assert_eq!(repo.read_snapshot_file(tip, "shared.bin").unwrap(), shared);
    assert!(repo.read_snapshot_file(tip, "lazy.bin").is_err());

    let layout = repo.load_layout(&Hash::of_bytes(&shared)).unwrap();
    fs::remove_file(repo.chunks.chunk_path(&layout.referenced_chunks()[0])).unwrap();
    let id = tracking(&repo).unwrap();
    repo.delete_remote_ref("origin", "main", &id).unwrap();
    assert!(matches!(
        repo.set_remote_ref("origin", "main", &id),
        Err(TalosError::ChunkNotFound(_))
    ));
}

fn partial_clone() -> Site {
    let site = populated();
    let source = format!("file://{}", site.base().join("remote").display());
    fs::remove_dir_all(site.base().join("receiver")).unwrap();
    TalosRepo::clone_subset(
        &source,
        &site.base().join("receiver"),
        "main",
        Some(1),
        true,
    )
    .unwrap();
    site
}

#[test]
fn t03_hydration_failure_keeps_promises_and_local_edits() {
    let path = "data.bin";
    let stat = |repo: &TalosRepo| repo.index.get_working_stat(path).unwrap().unwrap().hydrated;
    sweep(
        partial_clone,
        |site| receiver(site).hydrate(&[path.into()]).map(drop),
        |site, error, _| {
            let repo = receiver(site);
            let promised = repo.promises().unwrap().chunks;
            healthy(&repo);
            assert_eq!(stat(&repo), is_recorded(error));
            assert_eq!(repo.promises().unwrap().chunks, promised);
            assert!(!promised.is_empty());
            repo.hydrate(&[path.into()]).unwrap();
            assert_eq!(fs::read(repo.root.join(path)).unwrap(), noise(1, 90_000));
        },
    );
    let site = partial_clone();
    let repo = receiver(&site);
    fs::write(repo.root.join(path), b"local edit").unwrap();
    assert!(repo.hydrate(&[path.into()]).is_err());
    assert_eq!(fs::read(repo.root.join(path)).unwrap(), b"local edit");
}

#[test]
fn t04_interrupted_partial_fetch_and_deepen_stay_explainable() {
    let partial = |site: &Site| receiver(site).fetch_subset("origin", "main", Some(1), true, false);
    let history = || {
        let site = populated();
        site.commit(&[("a.txt", b"two\n")], "second");
        site.repo()
            .push_local_remote("origin", Some("main"))
            .unwrap();
        site
    };
    sweep(
        history,
        |site| partial(site).map(drop),
        |site, _, records| {
            let repo = receiver(site);
            let recorded = attempted(records, Event::TrackingUpdated);
            assert_eq!(tracking(&repo).is_some(), recorded);
            healthy(&repo);
            let report = partial(site).unwrap();
            assert_eq!(tracking(&repo), Some(report.snapshot_id));
            healthy(&repo);
        },
    );
    sweep(
        || {
            let site = history();
            partial(&site).unwrap();
            site
        },
        |site| {
            receiver(site)
                .fetch_subset("origin", "main", None, false, true)
                .map(drop)
        },
        |site, _, _| {
            let repo = receiver(site);
            healthy(&repo);
            repo.fetch_subset("origin", "main", None, false, true)
                .unwrap();
            let promises = repo.promises().unwrap();
            assert!(promises.chunks.is_empty() && promises.parents.is_empty());
            holds_everything(&repo, "refs/remotes/origin/main~1");
        },
    );
}

#[test]
fn t05_layout_may_precede_its_payload_but_not_a_reference() {
    let site = populated();
    let source = site.repo();
    let repo = receiver(&site);
    let tip = source.resolve_rev("HEAD").unwrap();
    let inventory = source.collect_sync_inventory("HEAD").unwrap();
    let copy = |kind: &str, ids: &[Hash]| {
        for id in ids {
            let raw = source.export_raw_blob(kind, id).unwrap();
            repo.import_raw_blob(kind, id, &raw).unwrap();
        }
    };
    copy("layout", &inventory.layouts);
    copy("object", &inventory.objects);
    repo.index_imported_snapshot(&tip).unwrap();
    for publish in [
        repo.set_branch_ref("early", &tip),
        repo.branch_create("early", Some(&tip.to_hex())).map(drop),
        repo.checkout(&tip.to_hex(), false, false).map(drop),
    ] {
        assert!(matches!(publish, Err(TalosError::ChunkNotFound(_))));
    }
    assert_eq!(repo.get_ref("refs/heads/early").unwrap(), None);
    copy("chunk", &inventory.chunks);
    repo.set_branch_ref("early", &tip).unwrap();
    holds_everything(&repo, "early");
}

#[test]
fn t05_live_layout_is_not_replaced_by_an_incomplete_one() {
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    let site = remote_site(&[("cad/wing.stl", &wing)]);
    let repo = receiver(&site);
    repo.write_file_raw("cad/wing.stl", &wing);
    let live = rows(&repo, "layouts");
    let content = Hash::of_bytes(&wing);
    let layout = repo.load_layout(&content).unwrap();
    let lost = repo.chunks.chunk_path(&layout.referenced_chunks()[0]);
    let bytes = fs::read(&lost).unwrap();
    fs::remove_file(&lost).unwrap();
    let replacement = site.repo().export_raw_blob("layout", &content).unwrap();
    assert!(repo
        .import_raw_blob("layout", &content, &replacement)
        .is_err());
    assert_eq!(rows(&repo, "layouts"), live);
    fs::write(&lost, bytes).unwrap();
    assert_eq!(
        repo.read_snapshot_file("HEAD", "cad/wing.stl").unwrap(),
        wing
    );
}

impl TalosRepo {
    fn write_file_raw(&self, path: &str, bytes: &[u8]) {
        let file = self.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
        let raw = AddOptions {
            force_raw_cdc: true,
            ..AddOptions::default()
        };
        self.add(&[path.into()], &raw).unwrap();
        commit(self, "raw").unwrap();
    }
}

#[test]
fn t06_restored_bundle_appears_whole_or_reports_uncertainty() {
    let restored = |site: &Site| site.base().join("restored");
    sweep(
        || {
            let site = populated();
            site.repo().tag_create("v1", None, Some("release")).unwrap();
            site.repo()
                .create_bundle("v1", &site.base().join("v1.talos"))
                .unwrap();
            site
        },
        |site| TalosRepo::restore_bundle(&site.base().join("v1.talos"), &restored(site)).map(drop),
        |site, error, records| {
            let target = restored(site);
            let renamed = records.iter().any(|record| {
                record.event == Event::Install
                    && record.outcome == Outcome::Succeeded
                    && record.path == target
            });
            assert_eq!(target.exists(), renamed);
            if renamed {
                assert!(error.storage_failure().unwrap().installed());
            } else {
                TalosRepo::restore_bundle(&site.base().join("v1.talos"), &target).unwrap();
            }
            let repo = TalosRepo::open(&target).unwrap();
            healthy(&repo);
            holds_everything(&repo, "v1");
        },
    );
}
