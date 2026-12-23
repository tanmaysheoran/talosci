#![cfg(unix)]

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use talos_core::cas::{Hash, LayoutBody, CDC_MAX_SIZE};
use talos_core::objects::ActorType;
use talos_core::repo::{AddOptions, TalosRepo};
use talos_core::TalosError;

const MIB: usize = 1024 * 1024;

fn commit(repo: &TalosRepo, message: &str) -> Hash {
    repo.add(&[".".into()], &AddOptions::default()).unwrap();
    repo.commit(message, None, ActorType::Human, vec![], None, vec![])
        .unwrap()
}

fn supports_sparse_allocation(dir: &Path) -> bool {
    let mut dense = tempfile::tempfile_in(dir).unwrap();
    let mut sparse = tempfile::tempfile_in(dir).unwrap();
    let mut bytes = vec![0; MIB];
    bytes[MIB - 1] = 1;
    dense.write_all(&bytes).unwrap();
    sparse.seek(SeekFrom::Start((MIB - 1) as u64)).unwrap();
    sparse.write_all(&[1]).unwrap();
    for file in [&dense, &sparse] {
        file.sync_all().unwrap();
    }
    sparse.metadata().unwrap().blocks() * 8 < dense.metadata().unwrap().blocks()
}

fn assert_materialized(path: &Path, expected: &[u8], executable: bool) -> fs::Metadata {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(metadata.is_file(), "{path:?}");
    assert_eq!(metadata.len(), expected.len() as u64, "{path:?}");
    assert_eq!(metadata.mode() & 0o111 != 0, executable, "{path:?}");
    let actual = fs::read(path).unwrap();
    assert_eq!(
        Hash::of_bytes(&actual),
        Hash::of_bytes(expected),
        "{path:?}"
    );
    assert!(actual == expected, "{path:?}");
    metadata
}

#[test]
fn checkout_and_clone_materialize_equal_bytes_and_keep_zero_blocks_sparse() {
    let dir = tempfile::tempdir().unwrap();
    let mut repo = TalosRepo::init(dir.path().join("source"), false).unwrap();
    commit(&repo, "before files");
    repo.branch_create("baseline", None).unwrap();

    let mut dense = vec![0; 2 * MIB + 53];
    blake3::Hasher::new()
        .update(b"dense fixture")
        .finalize_xof()
        .fill(&mut dense);
    let mut mixed = vec![0; 3 * CDC_MAX_SIZE as usize + 131];
    let head = 29 * 1024 + 71;
    let middle = CDC_MAX_SIZE as usize + 91;
    mixed[head..head + dense.len()].copy_from_slice(&dense);
    mixed[middle..middle + 83_007].fill(0xff);
    mixed[2 * CDC_MAX_SIZE as usize + 15_337] = 0x5a;
    let all_zero = vec![0; CDC_MAX_SIZE as usize + 117];
    let cases = [
        ("mixed.bin", mixed.as_slice(), true),
        ("zero.bin", all_zero.as_slice(), false),
        ("dense.bin", dense.as_slice(), false),
        ("empty.bin", &[][..], false),
    ];
    for (name, bytes, executable) in cases {
        let path = repo.root().join(name);
        fs::write(&path, bytes).unwrap();
        if executable {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let tip = commit(&repo, "raw files");
    let layout = repo.load_layout(&Hash::of_bytes(&mixed)).unwrap();
    let LayoutBody::RawCdc { chunks } = layout.body else {
        panic!("expected RAW CDC layout");
    };
    assert!(chunks.len() > 2);
    assert!(
        chunks.iter().any(|chunk| chunk.offset % 4096 != 0),
        "{chunks:?}"
    );
    assert!(chunks.iter().any(|chunk| {
        let offset = chunk.offset as usize;
        offset > head + dense.len() && mixed[offset - 1..offset + 1] == [0, 0]
    }));

    repo.checkout("baseline", false, false).unwrap();
    assert!(cases
        .iter()
        .all(|(name, _, _)| !repo.root().join(name).exists()));
    assert_eq!(repo.checkout("main", false, false).unwrap(), tip);
    let remote = dir.path().join("remote");
    let remote = remote.to_str().unwrap();
    repo.remote_add("origin", remote, None, None).unwrap();
    repo.push_local_remote("origin", None).unwrap();
    let (clone, _) =
        TalosRepo::clone_local_remote(remote, dir.path().join("clone"), "main", false).unwrap();
    assert_eq!(clone.read_head().unwrap().1, Some(tip));

    let probe = supports_sparse_allocation(dir.path());
    for workspace in [&repo, &clone] {
        for (name, expected, executable) in cases {
            let metadata = assert_materialized(&workspace.root().join(name), expected, executable);
            if probe && matches!(name, "mixed.bin" | "zero.bin") {
                assert!(metadata.blocks() * 512 < metadata.len() / 4, "{name}");
            }
        }
        let status = workspace.status().unwrap();
        assert!(status.modified.is_empty() && status.deleted.is_empty());
    }
}

#[test]
fn a_corrupt_or_missing_chunk_leaves_the_existing_checkout_intact() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), false).unwrap();
    let path = repo.root().join("data.bin");
    let previous = b"the previous workspace bytes";
    fs::write(&path, previous).unwrap();
    let baseline = commit(&repo, "previous");
    repo.branch_create("baseline", None).unwrap();
    let mut replacement = vec![0; 4 * CDC_MAX_SIZE as usize + 137];
    replacement[19] = 0xe1;
    fs::write(&path, &replacement).unwrap();
    let tip = commit(&repo, "zero padded");
    repo.checkout("baseline", false, false).unwrap();

    let layout = repo.load_layout(&Hash::of_bytes(&replacement)).unwrap();
    let LayoutBody::RawCdc { chunks } = layout.body else {
        panic!("expected RAW CDC layout");
    };
    assert!(chunks.len() > 4);
    let chunk = chunks.last().unwrap();
    let chunk_path = repo.chunks().chunk_path(&chunk.hash);
    let original_frame = fs::read(&chunk_path).unwrap();
    let mut corrupt_frame = vec![0];
    corrupt_frame.extend_from_slice(&replacement[chunk.offset as usize..]);
    corrupt_frame[1] ^= 0xff;

    fs::write(&chunk_path, corrupt_frame).unwrap();
    for missing in [false, true] {
        if missing {
            fs::remove_file(&chunk_path).unwrap();
        }
        let error = repo.checkout("main", false, false).unwrap_err();
        if missing {
            assert!(matches!(error, TalosError::ChunkNotFound(_)), "{error}");
        } else {
            assert!(
                matches!(error, TalosError::ChunkCorrupted { .. }),
                "{error}"
            );
        }
        assert_materialized(&path, previous, false);
        assert_eq!(
            TalosRepo::open(repo.root()).unwrap().read_head().unwrap(),
            (Some("baseline".into()), Some(baseline))
        );
        assert!(!repo.root().join(".talos/transition").exists());
    }

    fs::write(&chunk_path, original_frame).unwrap();
    assert_eq!(repo.checkout("main", false, false).unwrap(), tip);
    assert_materialized(&path, &replacement, false);
}
