use super::*;
use crate::repo::TALOS_DIR;

struct Checkout {
    site: Site,
    work: PathBuf,
    control: PathBuf,
}

impl Checkout {
    fn new() -> Self {
        let site = Site::with_history(&[("cad/a.txt", b"one\n"), ("docs/keep.txt", b"keep\n")]);
        site.repo().branch_create("old", None).unwrap();
        site.commit(
            &[("cad/a.txt", b"two\n"), ("docs/gone.txt", b"gone\n")],
            "new",
        );
        let work = site.work().canonicalize().unwrap();
        let control = work.join(TALOS_DIR);
        Self {
            site,
            work,
            control,
        }
    }

    fn synced_while(&self, dir: PathBuf, holds: impl Fn() -> bool + Send + Sync + 'static) -> bool {
        synced_while(&self.site, &dir, holds, |_| self.run().unwrap())
    }

    fn run(&self) -> Result<()> {
        TalosRepo::open(&self.work)?
            .checkout("old", false, false)
            .map(drop)
    }
}

fn reads(file: PathBuf, expected: &'static [u8]) -> impl Fn() -> bool + Send + Sync + 'static {
    move || fs::read(&file).is_ok_and(|bytes| bytes == expected)
}

#[test]
fn the_journal_is_named_on_disk_before_the_workspace_changes() {
    let checkout = Checkout::new();
    let journal = checkout.control.join("transition/journal.json");
    let untouched = reads(checkout.work.join("cad/a.txt"), b"two\n");
    assert!(checkout.synced_while(checkout.control.clone(), move || {
        journal.exists() && untouched()
    }));
}

#[test]
fn moved_originals_and_their_replacements_are_synced_where_they_land() {
    let checkout = Checkout::new();
    let transition = checkout.control.join("transition");
    let moved = transition.clone();
    assert!(checkout.synced_while(transition, move || {
        fs::read_dir(&moved).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().starts_with("old-"))
        })
    }));

    let checkout = Checkout::new();
    let cad = checkout.work.join("cad");
    let replaced = reads(cad.join("a.txt"), b"one\n");
    assert!(checkout.synced_while(cad, replaced));

    let checkout = Checkout::new();
    let docs = checkout.work.join("docs");
    let gone = docs.join("gone.txt");
    assert!(checkout.synced_while(docs, move || !gone.exists()));
}

#[test]
fn control_files_are_synced_before_the_transaction_commits() {
    let checkout = Checkout::new();
    let (_, records) = traced(&checkout.site.base(), || checkout.run());
    let written = first(&records, Event::HeadWritten);
    let after_head = &records[written..];
    assert!(synced_before(
        after_head,
        &checkout.control,
        Event::WorkspaceMarked
    ));
}

#[test]
fn recovery_syncs_restored_files_and_then_retires_the_journal() {
    let checkout = Checkout::new();
    let cad = checkout.work.join("cad");
    let restored = reads(cad.join("a.txt"), b"two\n");
    assert!(synced_while(&checkout.site, &cad, restored, |trace| {
        trace.once(Event::WorkspaceMarked, Action::Fail(EIO), |_| true);
        assert_fault(&checkout.run().unwrap_err());
    }));

    let checkout = Checkout::new();
    let transition = checkout.control.join("transition");
    assert!(checkout.synced_while(checkout.control.clone(), move || !transition.exists()));
}

#[test]
fn rollback_retries_barriers_for_restored_and_pruned_paths() {
    let site = Site::with_history(&[("cad/a.txt", b"one"), ("new/nested/file.txt", b"new")]);
    site.repo().branch_create("old", None).unwrap();
    fs::remove_dir_all(site.work().join("new")).unwrap();
    site.write("cad/a.txt", b"two");
    let repo = site.repo();
    repo.add(&[".".into()], &AddOptions::default()).unwrap();
    commit(&repo, "without the nested directory").unwrap();

    let work = repo.root().to_path_buf();
    let cad = work.join("cad");
    let transition = repo.talos_dir().join("transition");
    let restored = reads(cad.join("a.txt"), b"two");
    let fault_dir = cad.clone();
    let trace = Trace::install(&site.base());
    trace.once(Event::WorkspaceMarked, Action::Fail(EIO), |_| true);
    trace.once(Event::SyncDirectory, Action::Fail(EIO), move |dir| {
        dir == fault_dir && restored()
    });
    let error = repo.checkout("old", false, false).unwrap_err();
    assert_eq!(error.storage_failure().unwrap().path(), cad);
    assert_eq!(fs::read(cad.join("a.txt")).unwrap(), b"two");
    assert!(!work.join("new").exists());
    assert!(transition.is_dir());

    trace.take();
    let reopened = TalosRepo::open(&work).unwrap();
    let records = trace.take();
    let retired = records
        .iter()
        .rposition(|r| {
            r.event == Event::SyncDirectory
                && r.path == reopened.talos_dir()
                && r.outcome == Outcome::Succeeded
        })
        .unwrap();
    for dir in [&cad, &work] {
        assert!(records[..retired].iter().any(|r| {
            r.event == Event::SyncDirectory && r.path == *dir && r.outcome == Outcome::Succeeded
        }));
    }
    assert!(!transition.exists());
    assert_eq!(reopened.read_head().unwrap().0.as_deref(), Some("main"));
}

#[test]
fn directory_to_file_recovery_accepts_the_original_directory_shape() {
    for moved in [false, true] {
        let site = Site::with_history(&[("node", b"file")]);
        site.repo().branch_create("old", None).unwrap();
        fs::remove_file(site.work().join("node")).unwrap();
        site.write("node/child", b"child");
        let repo = site.repo();
        repo.add(&[".".into()], &AddOptions::default()).unwrap();
        commit(&repo, "directory").unwrap();

        let transition = repo.talos_dir().join("transition");
        let journal_dir = transition.clone();
        let trace = Trace::install(&site.base());
        if moved {
            trace.once(Event::SyncDirectory, Action::Fail(EIO), move |dir| {
                dir == journal_dir && journal_dir.join("old-0").exists()
            });
        } else {
            trace.nth(Event::SyncDirectory, 1, Action::Fail(EIO), move |dir| {
                dir == journal_dir
            });
        }
        assert_fault(&repo.checkout("old", false, false).unwrap_err());
        assert!(!transition.exists());
        assert_eq!(fs::read(site.work().join("node/child")).unwrap(), b"child");
        assert_eq!(repo.read_head().unwrap().0.as_deref(), Some("main"));
        repo.checkout("old", false, false).unwrap();
        assert_eq!(fs::read(site.work().join("node")).unwrap(), b"file");
    }
}

#[test]
fn a_replaced_restoration_is_not_mistaken_for_the_backup() {
    let checkout = Checkout::new();
    let cad = checkout.work.join("cad");
    let file = cad.join("a.txt");
    let restored = reads(file.clone(), b"two\n");
    let trace = Trace::install(&checkout.site.base());
    trace.once(Event::WorkspaceMarked, Action::Fail(EIO), |_| true);
    trace.once(Event::SyncDirectory, Action::Fail(EIO), move |dir| {
        dir == cad && restored()
    });
    assert_fault(&checkout.run().unwrap_err());
    fs::remove_file(&file).unwrap();
    fs::write(&file, b"two\n").unwrap();

    let error = TalosRepo::open(&checkout.work).err().unwrap();
    assert!(error.to_string().contains("external edit at cad/a.txt"));
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    let transition = checkout.control.join("transition");
    assert!(fs::read_dir(&transition).unwrap().any(|entry| {
        let entry = entry.unwrap();
        entry.file_name().to_string_lossy().starts_with("old-")
            && fs::read(entry.path()).unwrap() == b"two\n"
    }));

    let aside = checkout.work.join("my-edit.txt");
    fs::rename(&file, &aside).unwrap();
    TalosRepo::open(&checkout.work).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(fs::read(&aside).unwrap(), b"two\n");
    assert!(!transition.exists());
}

#[test]
fn a_modified_backup_is_not_restored_after_the_edit_is_moved_aside() {
    let checkout = Checkout::new();
    let cad = checkout.work.join("cad");
    let file = cad.join("a.txt");
    let restored = reads(file.clone(), b"two\n");
    let trace = Trace::install(&checkout.site.base());
    trace.once(Event::WorkspaceMarked, Action::Fail(EIO), |_| true);
    trace.once(Event::SyncDirectory, Action::Fail(EIO), move |dir| {
        dir == cad && restored()
    });
    assert_fault(&checkout.run().unwrap_err());

    fs::write(&file, b"edit in place\n").unwrap();
    let error = TalosRepo::open(&checkout.work).err().unwrap();
    assert!(error.to_string().contains("external edit at cad/a.txt"));
    let aside = checkout.work.join("my-edit.txt");
    fs::rename(&file, &aside).unwrap();

    let error = TalosRepo::open(&checkout.work).err().unwrap();
    assert!(error.to_string().contains("backup for cad/a.txt changed"));
    assert_eq!(fs::read(&aside).unwrap(), b"edit in place\n");
    assert!(!file.exists());
    assert!(checkout.control.join("transition/journal.json").exists());
}

#[test]
fn checkout_reconfirms_nested_directory_edges_after_retry() {
    let site = Site::with_history(&[("outer/inner/file.txt", b"new")]);
    site.repo().branch_create("old", None).unwrap();
    fs::remove_dir_all(site.work().join("outer")).unwrap();
    let repo = site.repo();
    repo.add(&[".".into()], &AddOptions::default()).unwrap();
    commit(&repo, "remove the nested directory").unwrap();

    let outer = repo.root().join("outer");
    let inner = outer.join("inner");
    let file = inner.join("file.txt");
    let failed_parent = outer.clone();
    let visible_child = inner.clone();
    let trace = Trace::install(&site.base());
    trace.once(Event::SyncDirectory, Action::Fail(EIO), move |dir| {
        dir == failed_parent && visible_child.is_dir()
    });
    assert_fault(&repo.checkout("old", false, false).unwrap_err());
    assert!(inner.is_dir());
    assert!(!file.exists());
    drop(trace);

    assert!(synced_while(&site, &outer, reads(file, b"new"), |_| {
        repo.checkout("old", false, false).unwrap();
    }));
}
