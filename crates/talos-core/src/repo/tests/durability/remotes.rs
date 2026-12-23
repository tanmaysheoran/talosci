use std::sync::Arc;

use super::*;
use crate::remote::{chunk_key, layout_key, object_key, LocalFsRemote, RemoteBackend};

const BRANCH: &str = "team/wing";
pub(super) const REF: &str = "refs/heads/team/wing";

pub(super) fn site() -> Site {
    let site = Site::with_history(&[("a.txt", b"one\n"), ("data.bin", &noise(1, 90_000))]);
    let url = format!("file://{}", site.base().join("remote").display());
    let mut repo = site.repo();
    repo.remote_add("origin", &url, None, None).unwrap();
    repo.branch_create(BRANCH, None).unwrap();
    repo.checkout(BRANCH, false, false).unwrap();
    site
}

pub(super) fn advanced() -> Site {
    let site = site();
    push(&site).unwrap();
    site.commit(
        &[("a.txt", b"two\n"), ("new.bin", &noise(2, 60_000))],
        "second",
    );
    site
}

pub(super) fn remote(site: &Site) -> LocalFsRemote {
    LocalFsRemote::open_or_create(site.base().join("remote")).unwrap()
}

pub(super) fn push(site: &Site) -> Result<crate::remote::SyncReport> {
    site.repo().push_local_remote("origin", Some(BRANCH))
}

pub(super) fn head(site: &Site) -> Hash {
    site.repo().resolve_rev("HEAD").unwrap()
}

fn assert_restorable(site: &Site) {
    let url = format!("file://{}", site.base().join("remote").display());
    let target = tempfile::tempdir().unwrap();
    let (clone, _) =
        TalosRepo::clone_local_remote(&url, target.path().join("clone"), BRANCH, false).unwrap();
    let mut files = site.state().files;
    files.remove(".talosignore");
    for (path, bytes) in files {
        assert_eq!(fs::read(clone.root.join(&path)).unwrap(), bytes, "{path}");
    }
}

fn published(records: &[Record]) -> bool {
    records.iter().any(|record| {
        record.event == Event::Install
            && record.outcome == Outcome::Succeeded
            && record.path.ends_with(REF)
    })
}

#[test]
fn t07_every_selected_key_is_confirmed_before_the_remote_ref() {
    let site = site();
    let root = site.base().join("remote");
    let check = |records: &[Record]| {
        let inventory = site.repo().collect_sync_inventory("HEAD").unwrap();
        for file in inventory
            .objects
            .iter()
            .map(object_key)
            .chain(inventory.layouts.iter().map(layout_key))
            .chain(inventory.chunks.iter().map(chunk_key))
        {
            check_durable(records, &root, &root.join(&file), |record| {
                record.event == Event::RefPublished
            })
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        }
    };
    let (report, records) = traced(&site.base(), || push(&site));
    assert!(report.chunks_transferred > 0);
    check(&records);
    site.commit(&[("a.txt", b"two\n")], "second");
    let (report, records) = traced(&site.base(), || push(&site));
    assert!(report.chunks_skipped > 0 && report.objects_skipped > 0);
    check(&records);
    assert_restorable(&site);
}

#[test]
fn corrupt_remote_chunks_are_rejected_on_put_and_publication() {
    let site = site();
    let repo = site.repo();
    let store = remote(&site);
    let inventory = repo.collect_sync_inventory("HEAD").unwrap();
    let id = inventory.chunks[0];
    let key = chunk_key(&id);
    let path = store.root().join(&key);
    let corrupt = b"not a chunk frame";
    assert!(store.put(&key, corrupt).is_err());
    assert!(!path.exists());

    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, corrupt).unwrap();
    repo.tag_create("v1", None, None).unwrap();
    assert!(push(&site).is_err());
    assert!(repo.push_local_remote_tag("origin", "v1").is_err());
    assert_eq!(store.get_ref(REF).unwrap(), None);
    assert_eq!(store.get_ref("refs/tags/v1").unwrap(), None);
    assert_eq!(fs::read(path).unwrap(), corrupt);
}

#[test]
fn t08_t11_failed_push_is_never_acknowledged() {
    sweep(
        advanced,
        |site| push(site).map(drop),
        |site, _, records| {
            let base = site.repo().resolve_rev("HEAD~1").unwrap();
            let expected = if published(records) { head(site) } else { base };
            assert_eq!(remote(site).get_ref(REF).unwrap(), Some(expected));
            let tracking = format!("refs/remotes/origin/{BRANCH}");
            let recorded = attempted(records, Event::TrackingUpdated);
            assert_eq!(
                site.repo().get_ref(&tracking).unwrap(),
                Some(if recorded { head(site) } else { base })
            );
            assert_eq!(push(site).unwrap().snapshot_id, head(site));
            assert_eq!(push(site).unwrap().objects_transferred, 0);
            assert_restorable(site);
        },
    );
}

#[test]
fn t08_visible_layout_after_a_failed_barrier_is_not_a_winner() {
    let site = site();
    let (error, records) = failing(
        &site.base(),
        Event::SyncDirectory,
        0,
        |path| {
            within(path, "remote/layouts")
                && fs::read_dir(path).is_ok_and(|mut dir| dir.next().is_some())
        },
        || push(&site),
    );
    let failure = error.storage_failure().unwrap();
    assert!(failure.installed());
    assert!(!attempted(&records, Event::RefPublished));
    assert_eq!(remote(&site).get_ref(REF).unwrap(), None);
}

#[test]
fn t09_concurrent_layout_winner_needs_its_own_chunks() {
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    let prepare = |complete: bool| {
        let site = site();
        site.commit(&[("cad/wing.stl", &wing)], "wing");
        let other = Site::new();
        other.write("wing.stl", &wing);
        let raw = AddOptions {
            force_raw_cdc: true,
            ..AddOptions::default()
        };
        other.repo().add(&["wing.stl".into()], &raw).unwrap();
        let content = Hash::of_bytes(&wing);
        let winner = other.repo().export_raw_blob("layout", &content).unwrap();
        assert_ne!(
            winner,
            site.repo().export_raw_blob("layout", &content).unwrap()
        );
        if complete {
            for chunk in other
                .repo()
                .load_layout(&content)
                .unwrap()
                .referenced_chunks()
            {
                let raw = other.repo().export_raw_blob("chunk", &chunk).unwrap();
                remote(&site).put(&chunk_key(&chunk), &raw).unwrap();
            }
        }
        let target = site.base().join("remote").join(layout_key(&content));
        let trace = Trace::install(&site.base());
        let destination = target.clone();
        trace.once(
            Event::SyncFile,
            Action::After(Arc::new(move || fs::write(&destination, &winner).unwrap())),
            move |path| path == target,
        );
        (push(&site), site, trace.take())
    };
    let (outcome, site, _) = prepare(false);
    assert!(outcome
        .unwrap_err()
        .to_string()
        .contains("is missing chunk"));
    assert_eq!(remote(&site).get_ref(REF).unwrap(), None);
    let (outcome, site, records) = prepare(true);
    outcome.unwrap();
    let raw = remote(&site).get(&layout_key(&Hash::of_bytes(&wing)));
    let winner: Layout = serde_json::from_slice(&raw.unwrap()).unwrap();
    for chunk in winner.referenced_chunks() {
        let path = site.base().join("remote").join(chunk_key(&chunk));
        let shard = path.parent().unwrap();
        assert!(synced_before(&records, shard, Event::RefPublished));
    }
    assert_restorable(&site);
}

pub(super) fn rewritten() -> Site {
    let site = advanced();
    site.repo().reset("HEAD~1", "hard").unwrap();
    site.commit(&[("a.txt", b"rewritten\n")], "rewritten");
    site
}

pub(super) fn lease(site: &Site) -> Result<crate::remote::SyncReport> {
    let repo = site.repo();
    let expected = repo.get_ref(&format!("refs/remotes/origin/{BRANCH}"))?;
    repo.push_local_remote_with_lease("origin", Some(BRANCH), expected.as_ref())
}

#[test]
fn t10_displaced_record_precedes_a_leased_replacement() {
    let old = |site: &Site| remote(site).get_ref(REF).unwrap();
    let recovery = |path: &Path| path.to_string_lossy().contains("/.talos-sync/recovery");
    for event in [Event::Install, Event::SyncDirectory] {
        let site = rewritten();
        let displaced = old(&site);
        let state = site.state();
        let (_, records) = failing(&site.base(), event, 0, recovery, || lease(&site));
        assert!(!attempted(&records, Event::RefPublished));
        assert_eq!(old(&site), displaced);
        assert_eq!(site.state(), state);
        lease(&site).unwrap();
        assert_eq!(old(&site), Some(head(&site)));
    }
}

#[test]
fn t11_lost_reference_response_is_reconciled_by_rereading() {
    let site = advanced();
    let trace = Trace::install(&site.base());
    trace.once(Event::RefPublished, Action::LoseResponse, |_| true);
    assert!(push(&site).is_err());
    drop(trace);
    assert_eq!(remote(&site).get_ref(REF).unwrap(), Some(head(&site)));
    push(&site).unwrap();
    assert_restorable(&site);
}

#[test]
fn t12_retries_confirm_matching_state_and_reject_conflicts() {
    let site = site();
    push(&site).unwrap();
    let store = remote(&site);
    let tip = head(&site);
    let same = || store.compare_and_swap_ref(REF, Some(&tip), &tip, None);
    failing(
        &site.base(),
        Event::ConfirmExisting,
        0,
        |path| path.ends_with(REF),
        same,
    );
    same().unwrap();
    let stale = Hash::of_bytes(b"stale");
    assert!(store
        .compare_and_swap_ref(REF, Some(&stale), &tip, None)
        .is_err());

    site.repo().tag_create("v1", None, Some("release")).unwrap();
    let tag = site.repo().tag_list().unwrap().remove(0);
    let push_tag = || site.repo().push_local_remote_tag("origin", "v1");
    push_tag().unwrap();
    let (_, records) = failing(
        &site.base(),
        Event::ConfirmExisting,
        0,
        |path| path.ends_with("refs/tags/v1"),
        push_tag,
    );
    assert!(!attempted(&records, Event::RefPublished));
    push_tag().unwrap();
    let mut conflicting = tag.clone();
    conflicting.annotation = None;
    assert!(matches!(
        store.put_tag(&conflicting),
        Err(TalosError::RefAlreadyExists(_))
    ));
    assert_eq!(store.get_tag("v1").unwrap(), Some(tag));
}

#[test]
fn t21_one_of_two_writers_with_the_same_expected_tip_wins() {
    let site = advanced();
    let store = remote(&site);
    let old = store.get_ref(REF).unwrap().unwrap();
    let targets = [head(&site), site.repo().resolve_rev("HEAD~1").unwrap()];
    let rival = Hash::of_bytes(b"rival");
    let trace = Trace::install(&site.base());
    let gate = trace.pause(Event::SyncFile, |path| path.ends_with(REF));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| store.compare_and_swap_ref(REF, Some(&old), &targets[0], None));
        gate.wait_reached();
        let blocked = store.compare_and_swap_ref(REF, Some(&old), &rival, None);
        assert!(blocked
            .unwrap_err()
            .to_string()
            .contains("locked by another writer"));
        gate.release();
        first.join().unwrap().unwrap();
    });
    assert!(store
        .compare_and_swap_ref(REF, Some(&old), &rival, None)
        .is_err());
    assert_eq!(store.get_ref(REF).unwrap(), Some(targets[0]));
}

#[test]
fn t22_stale_remote_lock_blocks_writes_and_is_preserved() {
    let site = advanced();
    let store = remote(&site);
    let old = store.get_ref(REF).unwrap();
    let lock = store
        .root()
        .join(".talos-sync/locks")
        .join(Hash::of_bytes(REF.as_bytes()).to_hex());
    fs::create_dir(&lock).unwrap();
    let error = push(&site).unwrap_err();
    assert!(error.to_string().contains("locked by another writer"));
    assert!(lock.is_dir());
    assert_eq!(store.get_ref(REF).unwrap(), old);
    fs::remove_dir(&lock).unwrap();
    push(&site).unwrap();
    assert_restorable(&site);
}
