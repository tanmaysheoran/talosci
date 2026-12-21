use std::fs;
use std::sync::{Arc, Barrier};

use talos_core::cas::Hash;
use talos_core::remote::{LocalFsRemote, RemoteBackend};
use talos_core::repo::TalosRepo;

#[test]
fn filesystem_ref_compare_and_swap_allows_one_concurrent_writer() {
    let directory = tempfile::tempdir().unwrap();
    let remote = LocalFsRemote::open_or_create(directory.path()).unwrap();
    let base = Hash::of_bytes(b"base");
    remote
        .compare_and_swap_ref("refs/heads/main", None, &base, None)
        .unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let writers = [Hash::of_bytes(b"first"), Hash::of_bytes(b"second")];
    let threads = writers.map(|tip| {
        let remote = remote.clone();
        let barrier = barrier.clone();
        std::thread::spawn(move || {
            let expected = remote.get_ref("refs/heads/main").unwrap();
            barrier.wait();
            remote.compare_and_swap_ref("refs/heads/main", expected.as_ref(), &tip, None)
        })
    });
    let [first, second] = threads.map(|thread| thread.join().unwrap());
    assert_ne!(first.is_ok(), second.is_ok());
    let expected_tip = if first.is_ok() {
        writers[0]
    } else {
        writers[1]
    };
    assert_eq!(
        remote.get_ref("refs/heads/main").unwrap(),
        Some(expected_tip)
    );
    assert!(remote.put_ref("refs/heads/main", &base).is_err());
    assert!(remote
        .compare_and_swap_ref("refs/heads/main", Some(&base), &base, None)
        .is_err());
}

#[cfg(unix)]
#[test]
fn filesystem_ref_and_blob_paths_cannot_escape_remote() {
    use std::os::unix::fs::symlink;
    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let remote = LocalFsRemote::open_or_create(directory.path()).unwrap();
    symlink(outside.path(), directory.path().join("refs/heads/redirect")).unwrap();
    symlink(outside.path(), directory.path().join("objects/ab")).unwrap();

    let target = Hash::of_bytes(b"reference");
    assert!(remote
        .compare_and_swap_ref("refs/heads/redirect/escape", None, &target, None)
        .is_err());
    assert!(remote
        .compare_and_swap_ref("refs/heads/../escape", None, &target, None)
        .is_err());
    assert!(remote.put("objects/ab/escape", b"blob").is_err());
    assert!(remote.list_refs().is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn clone_rejects_nonempty_destination_before_writing_metadata() {
    let directory = tempfile::tempdir().unwrap();
    let dest = directory.path().join("existing");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("keep.txt"), "untouched").unwrap();
    let remote = directory.path().join("remote");

    let result = TalosRepo::clone_local_remote(remote.to_str().unwrap(), &dest, "main", false);
    assert!(result.is_err());
    assert_eq!(
        fs::read_to_string(dest.join("keep.txt")).unwrap(),
        "untouched"
    );
    assert!(!dest.join(".talos").exists());
    assert!(!remote.exists());
}
