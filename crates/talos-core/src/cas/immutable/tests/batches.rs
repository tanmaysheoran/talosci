use std::collections::BTreeSet;

use super::*;
use crate::cas::store::Payload;

fn load(bytes: &[u8]) -> Result<(Hash, Payload)> {
    Ok((Hash::of_bytes(bytes), Payload::Raw(bytes.to_vec())))
}

fn put(stores: &Stores, chunks: &[Vec<u8>]) -> Result<Vec<Hash>> {
    stores.chunks.put_all(chunks, 1024, |bytes| load(bytes))
}

/// Siblings that share folders, chunks that do not, and one that compresses.
fn mixed() -> Vec<Vec<u8>> {
    let mut chunks = shard_siblings().to_vec();
    chunks.extend((0..40u32).map(|i| i.to_be_bytes().repeat(1 + i as usize * 9)));
    chunks.push(vec![7; 4096]);
    let mut seen = BTreeSet::new();
    chunks.retain(|chunk| seen.insert(chunk.clone()));
    chunks
}

fn assert_batch_durable(records: &[Record], stores: &Stores, chunks: &[Vec<u8>]) {
    for chunk in chunks {
        let path = stores.chunks.chunk_path(&Hash::of_bytes(chunk));
        check_durable(records, stores.chunks.root(), &path, stored)
            .unwrap_or_else(|reason| panic!("{}: {reason}", path.display()));
    }
}

#[test]
fn b01_a_batch_is_durable_behind_one_barrier_per_directory() {
    let chunks = mixed();
    let mut repeated = chunks.clone();
    repeated.extend_from_slice(&chunks[..5]);
    let stores = Stores::new();
    stores.chunks.put(&chunks[3]).unwrap();
    let trace = stores.trace();
    for fresh in [true, false] {
        let hashes = put(&stores, &repeated).unwrap();
        let expected: Vec<_> = repeated.iter().map(|chunk| Hash::of_bytes(chunk)).collect();
        assert_eq!(hashes, expected);
        let records = trace.take();
        assert_batch_durable(&records, &stores, &chunks);
        let count = |event| {
            let done =
                |record: &&Record| record.event == event && record.outcome == Outcome::Succeeded;
            records.iter().filter(done).count()
        };
        assert_eq!(
            count(Event::Install),
            if fresh { chunks.len() - 1 } else { 0 }
        );
        assert_eq!(
            count(Event::ConfirmExisting),
            if fresh { 1 } else { chunks.len() }
        );
        let root = stores.chunks.root();
        let synced: Vec<_> = records
            .iter()
            .filter(|record| {
                record.event == Event::SyncDirectory
                    && record.outcome == Outcome::Succeeded
                    && record.path.starts_with(root)
            })
            .map(|record| &record.path)
            .collect();
        let distinct: BTreeSet<_> = synced.iter().collect();
        assert!(
            synced.len() <= distinct.len() + 1,
            "only the root may repeat"
        );
    }
    for chunk in &chunks {
        assert_eq!(&stores.chunks.get(&Hash::of_bytes(chunk)).unwrap(), chunk);
    }
}

#[test]
fn b02_a_failure_acknowledges_nothing_and_a_retry_confirms_every_member() {
    let chunks = mixed();
    let failed = 17;
    let stages = [
        (Event::CreateDirectory, StoragePhase::CreateDirectory, false),
        (Event::WriteTemp, StoragePhase::WriteTemp, false),
        (Event::SyncFile, StoragePhase::SyncFile, false),
        (Event::Install, StoragePhase::Install, false),
        (Event::OpenDirectory, StoragePhase::OpenDirectory, true),
        (Event::SyncDirectory, StoragePhase::SyncParent, true),
        (Event::SyncDirectory, StoragePhase::SyncAncestor, true),
    ];
    for (event, phase, installed) in stages {
        let mut stores = Stores::new();
        let path = stores.chunks.chunk_path(&Hash::of_bytes(&chunks[failed]));
        let leaf = path.parent().unwrap().to_path_buf();
        let target = match phase {
            StoragePhase::SyncAncestor => leaf.parent().unwrap().to_path_buf(),
            StoragePhase::CreateDirectory
            | StoragePhase::OpenDirectory
            | StoragePhase::SyncParent => leaf,
            _ => path.clone(),
        };
        let trace = stores.trace();
        let fault = target.clone();
        trace.always(event, Action::Fail(EIO), move |path| path == fault);
        for _ in 0..2 {
            let error = put(&stores, &chunks).unwrap_err();
            let failure = error.storage_failure().expect("typed storage failure");
            assert_eq!((failure.phase(), failure.path()), (phase, target.as_path()));
            assert_eq!((failure.installed(), path.exists()), (installed, installed));
            assert!(!trace.take().iter().any(stored));
            stores.reopen();
        }
        trace.clear_rules();
        put(&stores, &chunks).unwrap();
        assert_batch_durable(&trace.take(), &stores, &chunks);
        for entry in walkdir::WalkDir::new(stores.chunks.root()) {
            let entry = entry.unwrap();
            let chunk = entry.path().extension().is_some_and(|kind| kind == "chk");
            assert!(entry.file_type().is_dir() || chunk, "{:?}", entry.path());
        }
    }
}

#[test]
fn b03_damaged_and_unsafe_existing_entries_are_kept_and_refused() {
    let chunks = mixed();
    let stores = Stores::new();
    let path = stores.chunks.chunk_path(&Hash::of_bytes(&chunks[9]));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"\0damaged").unwrap();
    let trace = stores.trace();
    assert!(matches!(
        put(&stores, &chunks).unwrap_err(),
        TalosError::ChunkCorrupted { .. }
    ));
    assert_eq!(fs::read(&path).unwrap(), b"\0damaged");
    assert!(!trace.take().iter().any(stored));

    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(put(&stores, &chunks)
        .unwrap_err()
        .storage_failure()
        .is_some());
    fs::remove_dir(&path).unwrap();
    put(&stores, &chunks).unwrap();
}

#[test]
fn b04_a_winner_that_appears_first_is_verified_and_kept() {
    let chunks = mixed();
    let stores = Stores::new();
    let hash = Hash::of_bytes(&chunks[chunks.len() - 1]);
    let path = stores.chunks.chunk_path(&hash);
    let winner = [&[0u8][..], &chunks[chunks.len() - 1]].concat();
    let trace = stores.trace();
    trace.once(
        Event::SyncFile,
        Action::After({
            let (path, winner) = (path.clone(), winner.clone());
            std::sync::Arc::new(move || fs::write(&path, &winner).unwrap())
        }),
        {
            let path = path.clone();
            move |at| at == path
        },
    );
    put(&stores, &chunks).unwrap();
    assert_eq!(fs::read(&path).unwrap(), winner);
    assert_batch_durable(&trace.take(), &stores, &chunks);
}
