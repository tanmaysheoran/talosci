use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::trace::{Action, Outcome, Trace};
use super::*;

const EIO: i32 = 5;
const EROFS: i32 = 30;
const EOPNOTSUPP: i32 = 95;

fn synced(trace: &Trace, dir: &Path) -> usize {
    trace
        .records()
        .iter()
        .filter(|record| {
            record.event == Event::SyncDirectory
                && record.path == dir
                && record.outcome == Outcome::Succeeded
        })
        .count()
}

fn synced_after_install(trace: &Trace) -> Vec<PathBuf> {
    let records = trace.take();
    let installed = records
        .iter()
        .position(|record| record.event == Event::Install && record.outcome == Outcome::Succeeded)
        .expect("installed");
    records[installed..]
        .iter()
        .filter(|record| {
            record.event == Event::SyncDirectory && record.outcome == Outcome::Succeeded
        })
        .map(|record| record.path.clone())
        .collect()
}

struct ShortWriter<W>(W);

impl<W: Write> Write for ShortWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(&bytes[..bytes.len().min(3)])
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[test]
fn d04_relative_and_nameless_destinations() {
    assert_eq!(
        containing_directory(Path::new("policy.json")).unwrap(),
        Path::new(".")
    );
    for nameless in ["", "/", ".."] {
        let error = replace_file(Path::new(nameless), b"x").unwrap_err();
        assert_eq!(
            error.storage_failure().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[test]
fn d05_unsafe_components_are_refused_before_any_write() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("base");
    let outside = root.path().join("outside");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(base.join("file"), b"x").unwrap();

    for target in ["../outside/a", "file/a"] {
        let error = create_dir_all_durable(&base, &base.join(target)).unwrap_err();
        assert_eq!(
            error.storage_failure().unwrap().phase(),
            StoragePhase::CreateDirectory
        );
    }
    assert!(create_dir_all_durable(&base, &outside).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, base.join("link")).unwrap();
        assert!(create_dir_all_durable(&base, &base.join("link/a")).is_err());
        assert!(install_immutable(&base, &base.join("link/key"), b"x").is_err());
    }
    assert!(install_immutable(&base, &base.join("file/key"), b"x").is_err());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    assert_eq!(fs::read(base.join("file")).unwrap(), b"x");
}

#[test]
fn d06_partial_payloads_never_reach_the_final_name() {
    let root = tempfile::tempdir().unwrap();
    let key = root.path().join("ab/key");
    let error = install_with(root.path(), &key, |file| {
        file.write_all(b"half")?;
        Err(io::Error::from_raw_os_error(28))
    })
    .unwrap_err();
    let failure = error.storage_failure().unwrap();
    assert_eq!(failure.phase(), StoragePhase::WriteTemp);
    assert_eq!(failure.os_code(), Some(28));
    assert!(!failure.installed());
    assert_eq!(fs::read_dir(root.path().join("ab")).unwrap().count(), 0);

    let config = root.path().join("config");
    replace_file(&config, b"previous").unwrap();
    let trace = Trace::install(root.path());
    trace.once(Event::WriteTemp, Action::Fail(28), |_| true);
    replace_file(&config, b"next").unwrap_err();
    assert_eq!(fs::read(&config).unwrap(), b"previous");

    let outcome = install_with(root.path(), &key, |file| {
        ShortWriter(file).write_all(b"complete payload")
    })
    .unwrap();
    assert_eq!(outcome, InstallOutcome::Installed);
    assert_eq!(fs::read(&key).unwrap(), b"complete payload");
}

#[test]
fn d07_replacement_reports_every_barrier_and_its_installation_state() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("state");
    replace_file(&file, b"old").unwrap();
    let trace = Trace::install(root.path());
    for (event, phase, installed) in [
        (Event::SyncFile, StoragePhase::SyncFile, false),
        (Event::Install, StoragePhase::Install, false),
        (Event::OpenDirectory, StoragePhase::OpenDirectory, true),
        (Event::SyncDirectory, StoragePhase::SyncParent, true),
    ] {
        fs::write(&file, b"old").unwrap();
        for code in [EIO, EROFS, EOPNOTSUPP] {
            trace.once(event, Action::Fail(code), |_| true);
            let error = replace_file(&file, b"new").unwrap_err();
            let failure = error.storage_failure().unwrap();
            assert_eq!(failure.phase(), phase);
            assert_eq!(failure.os_code(), Some(code));
            assert_eq!(failure.installed(), installed);
            assert!(std::error::Error::source(failure).is_some());
            let expected: &[u8] = if installed { b"new" } else { b"old" };
            assert_eq!(fs::read(&file).unwrap(), expected);
        }
    }
    replace_file(&file, b"final").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"final");
}

#[test]
fn missing_directories_are_confirmed_one_edge_at_a_time() {
    let root = tempfile::tempdir().unwrap();
    let trace = Trace::install(root.path());
    let leaf = root.path().join("a/b");
    establish_directory(&leaf).unwrap();
    assert_eq!(synced(&trace, root.path()), 1);
    assert_eq!(synced(&trace, &root.path().join("a")), 2);
    assert_eq!(synced(&trace, &leaf), 1);

    trace.take();
    trace.once(Event::SyncDirectory, Action::Fail(EIO), {
        let parent = leaf.clone();
        move |path| path == parent
    });
    establish_directory(&leaf.join("c")).unwrap_err();
    assert!(leaf.join("c").is_dir());
    trace.take();
    establish_directory(&leaf.join("c/d")).unwrap();
    assert_eq!(
        synced(&trace, &leaf),
        1,
        "interrupted edge is confirmed again"
    );
}

#[test]
fn chains_stop_at_their_boundary_and_reject_unreachable_ones() {
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join("store");
    fs::create_dir_all(store.join("ab/cd")).unwrap();
    fs::create_dir_all(store.join("ab/ef")).unwrap();
    let trace = Trace::install(root.path());
    let mut chain = DirectoryChain::new(&store);
    for key in ["ab/cd/1", "ab/ef/2", "ab/cd/3"] {
        chain.cover(&store.join(key)).unwrap();
    }
    chain.sync().unwrap();
    let order: Vec<_> = trace
        .take()
        .into_iter()
        .filter(|record| {
            record.event == Event::SyncDirectory && record.outcome == Outcome::Succeeded
        })
        .map(|record| record.path)
        .collect();
    assert_eq!(
        order,
        [
            store.join("ab/cd"),
            store.join("ab/ef"),
            store.join("ab"),
            store.clone()
        ]
    );
    assert!(sync_parent_chain(&root.path().join("elsewhere/key"), &store).is_err());
    assert!(sync_parent_chain(&store.join("../key"), &store).is_err());
}

#[test]
fn directory_publication_reports_uncertainty_without_removing_the_result() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("work/result");
    let destination = root.path().join("project");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("data"), b"x").unwrap();
    let trace = Trace::install(root.path());
    trace.once(Event::Install, Action::Fail(EIO), |_| true);
    let error = publish_directory(&source, &destination).unwrap_err();
    assert!(!error.storage_failure().unwrap().installed());
    assert!(!destination.exists());

    trace.once(Event::SyncDirectory, Action::Fail(EIO), |_| true);
    let error = publish_directory(&source, &destination).unwrap_err();
    assert!(error.storage_failure().unwrap().installed());
    assert_eq!(fs::read(destination.join("data")).unwrap(), b"x");
}

#[test]
fn replacement_and_publication_sync_every_directory_that_names_the_result() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let lock = base.join("lock");
    fs::create_dir(&lock).unwrap();
    let file = base.join("refs/heads/wing");
    let chain = [base.join("refs/heads"), base.join("refs"), base.into()];
    let trace = Trace::install(base);
    for bytes in [b"old", b"new"] {
        replace_from(&lock, base, &file, bytes).unwrap();
        assert_eq!(
            synced_after_install(&trace),
            [&chain[..], std::slice::from_ref(&lock)].concat()
        );
        replace_owned_file(&file, bytes, base).unwrap();
        assert_eq!(
            synced_after_install(&trace),
            [&chain[..1], &chain[..]].concat()
        );
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }

    let source = base.join("work/result");
    fs::create_dir_all(&source).unwrap();
    publish_directory(&source, &base.join("refs/project")).unwrap();
    assert_eq!(
        synced_after_install(&trace),
        [base.join("refs"), base.join("work")]
    );
}

#[cfg(unix)]
#[test]
fn d12_unreadable_directories_fail_without_a_success() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let locked = root.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o300)).unwrap();
    let readable = fs::File::open(&locked).is_ok();
    let outcome = replace_file(&locked.join("key"), b"x");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    if readable {
        outcome.unwrap();
        return;
    }
    let error = outcome.unwrap_err();
    let failure = error.storage_failure().unwrap();
    assert_eq!(failure.phase(), StoragePhase::OpenDirectory);
    assert_eq!(failure.kind(), io::ErrorKind::PermissionDenied);
    assert!(failure.installed());
    assert_eq!(fs::read(locked.join("key")).unwrap(), b"x");
}
