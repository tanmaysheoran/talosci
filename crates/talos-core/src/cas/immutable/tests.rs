use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::super::durability::oracle::check_durable;
use super::super::durability::trace::{Action, Outcome, Record, Trace};
use super::super::durability::{Event, StoragePhase};
use super::super::objects::{serialize_canonical, FsObjectStore};
use super::super::store::{ChunkSink, ChunkSource, FsChunkStore};
use super::super::Hash;
use crate::error::{Result, TalosError};

mod batches;
mod groups;
mod races;

const EIO: i32 = 5;

struct Stores {
    dir: tempfile::TempDir,
    chunks: FsChunkStore,
    objects: FsObjectStore,
}

impl Stores {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (chunks, objects) = Self::open(dir.path());
        Self {
            dir,
            chunks,
            objects,
        }
    }

    fn open(root: &Path) -> (FsChunkStore, FsObjectStore) {
        (
            FsChunkStore::new(root.join("store/chunks")).unwrap(),
            FsObjectStore::new(root.join("store/objects")).unwrap(),
        )
    }

    fn reopen(&mut self) {
        (self.chunks, self.objects) = Self::open(self.dir.path());
    }

    fn trace(&self) -> Trace {
        Trace::install(self.dir.path())
    }
}

#[derive(Debug, Clone, Copy)]
enum Writer {
    Raw,
    Compressed,
    Verified,
    Incompressible,
    Json,
    ImportedJson,
}

const WRITERS: [Writer; 6] = [
    Writer::Raw,
    Writer::Compressed,
    Writer::Verified,
    Writer::Incompressible,
    Writer::Json,
    Writer::ImportedJson,
];

fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 56) as u8
        })
        .collect()
}

impl Writer {
    fn payload(self) -> Vec<u8> {
        match self {
            Self::Raw => b"one".to_vec(),
            Self::Compressed => vec![0; 4096],
            Self::Verified => b"incoming".to_vec(),
            Self::Incompressible => noise(512),
            Self::Json => serialize_canonical(&json!({"kind": "ordinary"})).unwrap().1,
            Self::ImportedJson => b"{ \"b\": 1,\n  \"a\": 2 }".to_vec(),
        }
    }

    fn put(self, stores: &Stores) -> Result<()> {
        let bytes = self.payload();
        let hash = Hash::of_bytes(&bytes);
        match self {
            Self::Raw | Self::Compressed => stores.chunks.put(&bytes).map(drop),
            Self::Verified => {
                let mut framed = vec![0];
                framed.extend(&bytes);
                stores.chunks.put_framed_verified(&hash, &framed)
            }
            Self::Incompressible => stores.chunks.put_incompressible(&hash, &bytes),
            Self::Json => stores.objects.put(&json!({"kind": "ordinary"})).map(drop),
            Self::ImportedJson => stores.objects.put_verified(&hash, &bytes),
        }
    }

    fn path(self, stores: &Stores) -> PathBuf {
        let hash = Hash::of_bytes(&self.payload());
        match self {
            Self::Json | Self::ImportedJson => stores.objects.object_path(&hash),
            _ => stores.chunks.chunk_path(&hash),
        }
    }

    fn boundary(self, stores: &Stores) -> &Path {
        match self {
            Self::Json | Self::ImportedJson => stores.objects.root(),
            _ => stores.chunks.root(),
        }
    }

    fn verify(self, stores: &Stores) {
        let bytes = self.payload();
        let hash = Hash::of_bytes(&bytes);
        match self {
            Self::Json | Self::ImportedJson => {
                assert_eq!(fs::read(stores.objects.object_path(&hash)).unwrap(), bytes)
            }
            _ => assert_eq!(stores.chunks.get(&hash).unwrap(), bytes),
        }
    }
}

fn stored(record: &Record) -> bool {
    matches!(record.event, Event::ChunkStored | Event::ObjectStored)
}

fn assert_durable(trace: &[Record], stores: &Stores, writer: Writer) {
    let (path, boundary) = (writer.path(stores), writer.boundary(stores));
    check_durable(trace, boundary, &path, |record| {
        stored(record) && record.path == path
    })
    .unwrap_or_else(|reason| panic!("{writer:?}: {reason}"));
}

#[test]
fn d01_fresh_keys_complete_their_whole_chain() {
    for writer in WRITERS {
        let stores = Stores::new();
        let trace = stores.trace();
        writer.put(&stores).unwrap();
        let records = trace.take();
        assert_durable(&records, &stores, writer);
        assert!(records
            .iter()
            .any(|record| record.event == Event::SyncDirectory
                && record.path.ends_with("store")
                && record.outcome == Outcome::Succeeded));
        writer.verify(&stores);
    }
}

fn shard_siblings() -> [Vec<u8>; 4] {
    let mut seen = std::collections::HashMap::<String, Vec<(String, Vec<u8>)>>::new();
    let mut leaf = None;
    let mut branch = None;
    for value in 0u32..100_000 {
        let bytes = value.to_le_bytes().to_vec();
        let (first, second) = Hash::of_bytes(&bytes).shard_prefix();
        let known = seen.entry(first.to_string()).or_default();
        for (other, previous) in known.iter() {
            if *other == second && leaf.is_none() {
                leaf = Some((previous.clone(), bytes.clone()));
            } else if *other != second && branch.is_none() {
                branch = Some((previous.clone(), bytes.clone()));
            }
        }
        known.push((second.to_string(), bytes));
        if let (Some(leaf), Some(branch)) = (&leaf, &branch) {
            return [
                leaf.0.clone(),
                leaf.1.clone(),
                branch.0.clone(),
                branch.1.clone(),
            ];
        }
    }
    panic!("bounded shard search failed");
}

#[test]
fn d02_every_sibling_gets_its_own_barrier() {
    let [first, second, left, right] = shard_siblings();
    for pair in [[first, second], [left, right]] {
        let stores = Stores::new();
        let trace = stores.trace();
        for bytes in pair {
            stores.chunks.put(&bytes).unwrap();
            let path = stores.chunks.chunk_path(&Hash::of_bytes(&bytes));
            check_durable(&trace.take(), stores.chunks.root(), &path, stored).unwrap();
        }
    }
}

#[test]
fn d03_interrupted_shard_creation_is_established_again() {
    for writer in WRITERS {
        let stores = Stores::new();
        let trace = stores.trace();
        let shard = writer.path(&stores).parent().unwrap().to_path_buf();
        trace.once(Event::SyncDirectory, Action::Fail(EIO), {
            let first = shard.parent().unwrap().to_path_buf();
            move |path| path == first
        });
        writer.put(&stores).unwrap_err();
        assert!(!writer.path(&stores).exists());
        trace.take();
        writer.put(&stores).unwrap();
        assert_durable(&trace.take(), &stores, writer);
    }
}

#[test]
fn d07_to_d13_failures_report_their_edge_and_a_retry_confirms_again() {
    let stages = [
        (Event::WriteTemp, StoragePhase::WriteTemp, false),
        (Event::SyncFile, StoragePhase::SyncFile, false),
        (Event::Install, StoragePhase::Install, false),
        (Event::OpenDirectory, StoragePhase::OpenDirectory, true),
        (Event::SyncDirectory, StoragePhase::SyncParent, true),
        (Event::SyncDirectory, StoragePhase::SyncAncestor, true),
    ];
    for writer in WRITERS {
        for (event, phase, installed) in stages {
            for code in [EIO, 13, 28, 30, 95] {
                let mut stores = Stores::new();
                let path = writer.path(&stores);
                let leaf = path.parent().unwrap().to_path_buf();
                fs::create_dir_all(&leaf).unwrap();
                let target = match phase {
                    StoragePhase::SyncAncestor => writer.boundary(&stores).to_path_buf(),
                    StoragePhase::OpenDirectory | StoragePhase::SyncParent => leaf,
                    _ => path.clone(),
                };
                let trace = stores.trace();
                let fault = target.clone();
                trace.always(event, Action::Fail(code), move |path| path == fault);
                let error = writer.put(&stores).unwrap_err();
                let failure = error.storage_failure().expect("typed storage failure");
                assert_eq!((failure.phase(), failure.path()), (phase, target.as_path()));
                assert_eq!(failure.os_code(), Some(code));
                assert_eq!((failure.installed(), path.exists()), (installed, installed));
                assert!(!trace.take().iter().any(stored));

                stores.reopen();
                if installed {
                    writer.put(&stores).unwrap_err();
                    assert!(!trace.take().iter().any(stored));
                }
                trace.clear_rules();
                writer.put(&stores).unwrap();
                assert_durable(&trace.take(), &stores, writer);
                writer.verify(&stores);
                writer.put(&stores).unwrap();
                assert_durable(&trace.take(), &stores, writer);
            }
        }
    }
}

#[test]
fn d11_failed_root_confirmation_is_never_cached() {
    let stores = Stores::new();
    let trace = stores.trace();
    let store = stores.dir.path().canonicalize().unwrap().join("store");
    trace.always(Event::SyncDirectory, Action::Fail(EIO), move |path| {
        path == store
    });
    for _ in 0..2 {
        Writer::Raw.put(&stores).unwrap_err();
        assert!(!Writer::Raw.path(&stores).exists());
    }
    trace.clear_rules();
    Writer::Raw.put(&stores).unwrap();
}

#[test]
fn confirmation_through_a_new_handle_establishes_its_root_once() {
    let mut stores = Stores::new();
    let hash = stores.chunks.put(b"one").unwrap().hash;
    stores.reopen();
    let trace = stores.trace();
    let store = stores.dir.path().canonicalize().unwrap().join("store");
    let established = |trace: &Trace| {
        trace
            .take()
            .iter()
            .filter(|record| record.path == store && record.outcome == Outcome::Succeeded)
            .any(|record| record.event == Event::SyncDirectory)
    };
    stores.chunks.confirm(&[hash]).unwrap();
    assert!(established(&trace));
    stores.chunks.confirm(&[hash]).unwrap();
    assert!(!established(&trace));
}

#[test]
fn d17_invalid_existing_entries_are_preserved_and_refused() {
    for writer in WRITERS {
        let stores = Stores::new();
        let path = writer.path(&stores);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"\x00damaged").unwrap();
        assert!(matches!(
            writer.put(&stores),
            Err(TalosError::ChunkCorrupted { .. })
        ));
        assert_eq!(fs::read(&path).unwrap(), b"\x00damaged");

        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        writer.put(&stores).unwrap_err();
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        #[cfg(unix)]
        {
            let elsewhere = stores.dir.path().join("elsewhere");
            writer.put(&stores).unwrap();
            fs::rename(&path, &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
            writer.put(&stores).unwrap_err();
            assert!(path.is_symlink());
        }
    }
}

#[test]
fn d18_and_d19_preserve_the_first_valid_representation() {
    let stores = Stores::new();
    let bytes = vec![7; 4096];
    let hash = stores.chunks.put(&bytes).unwrap().hash;
    let compressed = fs::read(stores.chunks.chunk_path(&hash)).unwrap();
    let mut raw = vec![0];
    raw.extend(&bytes);
    assert_ne!(raw, compressed);
    stores.chunks.put_framed_verified(&hash, &raw).unwrap();
    assert_eq!(
        fs::read(stores.chunks.chunk_path(&hash)).unwrap(),
        compressed
    );
    assert!(stores
        .chunks
        .put_framed_verified(&hash, b"\x00other")
        .is_err());

    Writer::ImportedJson.put(&stores).unwrap();
    Writer::ImportedJson.verify(&stores);
}

#[test]
fn d20_reads_and_inventories_add_no_barriers() {
    let stores = Stores::new();
    for writer in WRITERS {
        writer.put(&stores).unwrap();
    }
    let raw = Hash::of_bytes(&Writer::Raw.payload());
    let leaf = stores.chunks.chunk_path(&raw);
    fs::write(
        leaf.with_file_name(format!(".tmp{}", raw.to_hex())),
        b"remnant",
    )
    .unwrap();
    let trace = stores.trace();
    let (chunks, objects) = Stores::open(stores.dir.path());
    chunks.get(&raw).unwrap();
    chunks.get_framed(&raw).unwrap();
    assert!(chunks.exists(&raw) && !chunks.exists(&Hash::of_bytes(b"absent")));
    assert_eq!(chunks.list_all().unwrap().len(), 4);
    assert_eq!(objects.list_all().unwrap().len(), 2);
    objects
        .get::<serde_json::Value>(&Hash::of_bytes(&Writer::Json.payload()))
        .unwrap();
    assert!(trace.take().is_empty());
}

#[test]
fn batches_confirm_every_member_and_reject_missing_ones() {
    let stores = Stores::new();
    let hashes: Vec<_> = (0u32..40)
        .map(|value| stores.chunks.put(&value.to_le_bytes()).unwrap().hash)
        .collect();
    let trace = stores.trace();
    stores.chunks.confirm(&hashes).unwrap();
    let last = stores.chunks.chunk_path(hashes.last().unwrap());
    trace.once(Event::SyncDirectory, Action::Fail(EIO), {
        let leaf = last.parent().unwrap().to_path_buf();
        move |path| path == leaf
    });
    stores.chunks.confirm(&hashes).unwrap_err();
    fs::write(&last, b"\x00changed").unwrap();
    stores.chunks.confirm(&hashes).unwrap_err();
    fs::remove_file(&last).unwrap();
    assert!(matches!(
        stores.chunks.confirm(&hashes),
        Err(TalosError::ChunkNotFound(_))
    ));
}
