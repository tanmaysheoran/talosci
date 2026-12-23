use super::transfer::{connect, healthy, populated, receiver};
use super::*;

fn shallow() -> Site {
    let site = populated();
    site.commit(&[("a.txt", b"two\n")], "second");
    push(&site);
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
    let other = Site::with_history(&[("other.txt", b"unrelated\n")]);
    connect(&mut other.repo(), &site.base().join("remote"));
    other
        .repo()
        .push_local_branch("origin", None, Some("side"), None)
        .unwrap();
    site
}

fn push(site: &Site) {
    let repo = site.repo();
    repo.push_local_remote("origin", Some("main")).unwrap();
}

fn leave_unconfirmed(file: &Path, bytes: &[u8]) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

#[test]
fn promised_history_is_saved_before_its_snapshots_are_indexed() {
    let site = populated();
    let repo = receiver(&site);
    repo.fetch_subset("origin", "main", None, false, false)
        .unwrap();
    for name in ["second.txt", "third.txt"] {
        site.commit(&[(name, b"one\n")], name);
    }
    push(&site);
    let (report, records) = traced(&site.base(), || {
        repo.fetch_subset("origin", "main", Some(1), false, false)
    });
    assert_eq!(report.layouts_transferred, 0);
    assert!(first(&records, Event::PromisesSaved) < first(&records, Event::SnapshotIndexed));
    healthy(&repo);
}

#[test]
fn a_promise_is_retired_only_for_confirmed_content() {
    let site = shallow();
    let source = site.repo();
    let repo = receiver(&site);
    let before = repo.promises().unwrap();
    let fetch = || repo.fetch_subset("origin", "side", None, false, false);

    let chunk = *before.chunks.iter().next().unwrap();
    let file = repo.chunks.chunk_path(&chunk);
    leave_unconfirmed(&file, &source.export_raw_blob("chunk", &chunk).unwrap());
    refuses_unconfirmed(&site, file, fetch);
    assert!(repo.promises().unwrap().chunks.contains(&chunk));
    fetch().unwrap();
    assert!(!repo.promises().unwrap().chunks.contains(&chunk));
    healthy(&repo);
}

#[test]
fn a_completed_parent_is_confirmed_before_its_promise_is_retired() {
    let site = shallow();
    let repo = receiver(&site);
    let promised = repo.promises().unwrap().parents;
    let parent = *promised.values().next().unwrap().first().unwrap();
    repo.fetch_local_remote("origin", Some("main"), false)
        .unwrap();
    assert_eq!(repo.promises().unwrap().parents, promised);
    let fetch = || repo.fetch_subset("origin", "side", None, false, false);
    refuses_unconfirmed(&site, repo.objects.object_path(&parent), fetch);
    assert_eq!(repo.promises().unwrap().parents, promised);
    fetch().unwrap();
    assert!(repo.promises().unwrap().parents.is_empty());
    healthy(&repo);
}

#[test]
fn a_partially_imported_parent_stays_promised() {
    let site = shallow();
    let source = site.repo();
    let repo = receiver(&site);
    let parent = *repo
        .promises()
        .unwrap()
        .parents
        .values()
        .next()
        .and_then(|parents| parents.iter().next())
        .unwrap();
    let raw = source.export_raw_blob("object", &parent).unwrap();
    leave_unconfirmed(&repo.objects.object_path(&parent), &raw);
    assert!(repo.index_imported_snapshot(&parent).is_err());
    assert!(!repo.index.has_snapshot(&parent).unwrap());
    assert!(repo.set_branch_ref("incomplete", &parent).is_err());
    assert_eq!(repo.get_ref("refs/heads/incomplete").unwrap(), None);
    assert_eq!(
        repo.log(Some("refs/remotes/origin/main"), 0).unwrap().len(),
        1
    );
    repo.fetch_subset("origin", "side", None, false, false)
        .unwrap();
    assert_eq!(
        repo.log(Some("refs/remotes/origin/main"), 0).unwrap().len(),
        1
    );
    assert!(repo.resolve_rev("refs/remotes/origin/main~1").is_err());
    healthy(&repo);
    repo.fetch_subset("origin", "main", None, false, true)
        .unwrap();
    assert!(repo.promises().unwrap().parents.is_empty());
    healthy(&repo);
}

#[test]
fn blobless_fetch_refuses_an_inaccessible_chunk_shard() {
    let site = populated();
    let repo = receiver(&site);
    let id = site.repo().collect_sync_inventory("HEAD").unwrap().chunks[0];
    let file = repo.chunks.chunk_path(&id);
    let shard = file.parent().unwrap();
    fs::create_dir_all(shard.parent().unwrap()).unwrap();
    fs::write(shard, b"not a directory").unwrap();
    assert!(repo
        .fetch_subset("origin", "main", None, true, false)
        .is_err());
    assert_eq!(repo.get_ref("refs/remotes/origin/main").unwrap(), None);
    assert!(repo.promises().unwrap().chunks.is_empty());
    fs::remove_file(shard).unwrap();
    repo.fetch_subset("origin", "main", None, true, false)
        .unwrap();
    assert!(repo.promises().unwrap().chunks.contains(&id));
}

#[test]
fn hydration_confirms_chunks_left_by_an_earlier_attempt() {
    let site = shallow();
    let source = site.repo();
    let repo = receiver(&site);
    let layout = repo.load_layout(&Hash::of_bytes(&noise(1, 90_000)));
    let chunk = layout.unwrap().referenced_chunks()[0];
    let file = repo.chunks.chunk_path(&chunk);
    leave_unconfirmed(&file, &source.export_raw_blob("chunk", &chunk).unwrap());
    let hydrate = || repo.hydrate(&["data.bin".into()]);
    refuses_unconfirmed(&site, file, hydrate);
    assert!(!fs::exists(repo.root.join("data.bin")).unwrap());
    hydrate().unwrap();
    assert_eq!(
        fs::read(repo.root.join("data.bin")).unwrap(),
        noise(1, 90_000)
    );
}

#[test]
fn an_imported_layout_confirms_the_chunks_it_finds() {
    let bytes = noise(1, 90_000);
    let site = Site::with_history(&[("data.bin", &bytes)]);
    let source = site.repo();
    fs::create_dir(site.base().join("receiver")).unwrap();
    let repo = TalosRepo::init(site.base().join("receiver"), true).unwrap();
    let content = Hash::of_bytes(&bytes);
    let chunk = source.load_layout(&content).unwrap().referenced_chunks()[0];
    let file = repo.chunks.chunk_path(&chunk);
    leave_unconfirmed(&file, &source.export_raw_blob("chunk", &chunk).unwrap());
    let raw = source.export_raw_blob("layout", &content).unwrap();
    let import = || repo.import_raw_blob("layout", &content, &raw);
    refuses_unconfirmed(&site, file, import);
    assert!(repo.index.get_layout(&content).unwrap().is_none());
    import().unwrap();
}

#[test]
fn competing_layout_imports_and_gc_share_the_repository_lock() {
    let site = populated();
    let first = receiver(&site);
    let second = receiver(&site);
    let bytes = noise(1, 90_000);
    let content = Hash::of_bytes(&bytes);
    let raw = site.repo().export_raw_blob("layout", &content).unwrap();
    let lock = File::options()
        .read(true)
        .write(true)
        .open(second.common_dir.join("write.lock"))
        .unwrap();
    let trace = Trace::install(&site.base());
    let gate = trace.pause(Event::Install, |path| within(path, "store/objects"));
    let writer = std::thread::spawn(move || first.import_raw_blob("layout", &content, &raw));
    gate.wait_reached();
    let competing = fs2::FileExt::try_lock_exclusive(&lock);
    gate.release();
    assert_eq!(
        competing.unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    writer.join().unwrap().unwrap();
    second
        .fetch_local_remote("origin", Some("main"), false)
        .unwrap();
    let tip = second.resolve_rev("refs/remotes/origin/main").unwrap();
    second.set_branch_ref("live", &tip).unwrap();
    assert_eq!(
        second.read_snapshot_file("live", "data.bin").unwrap(),
        bytes
    );
}
