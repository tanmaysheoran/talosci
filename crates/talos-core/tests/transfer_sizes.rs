use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;

use talos_core::cas::{ChunkRef, ChunkSink, FsChunkStore, FsObjectStore, Hash, Layout};
use talos_core::index::SqliteIndex;
use talos_core::objects::ActorType;
use talos_core::remote::{
    chunk_key, fetch_from_backend, layout_key, object_key, push_to_backend, LocalFsRemote,
    RemoteBackend,
};
use talos_core::repo::{AddOptions, TalosRepo};
use talos_core::{Result, TalosError};

#[test]
fn measured_read_verifies_the_exact_encoded_frame_and_all_decoded_members() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), false).unwrap();
    let raw = vec![23; 1 << 20];
    let encoded = zstd::stream::encode_all(raw.as_slice(), 3).unwrap();
    let frame = [&[1][..], &encoded, &encoded].concat();
    let key = Hash::of_bytes(&raw.repeat(2));
    let size = frame.len() as u64;
    repo.import_raw_blob("chunk", &key, &frame).unwrap();
    assert_eq!(
        repo.export_verified_blob("chunk", &key, size).unwrap(),
        frame
    );
    for wrong in [0, size - 1, size + 1, (64 << 20) + 1] {
        assert!(repo.export_verified_blob("chunk", &key, wrong).is_err());
    }
    let chunks = FsChunkStore::new(temp.path().join(".talos/store/chunks")).unwrap();
    let file = chunks.chunk_path(&key);
    for invalid in [
        &frame[..frame.len() - 1],
        &frame[..1 + encoded.len()],
        &[2],
        &[],
    ] {
        fs::write(&file, invalid).unwrap();
        assert!(repo
            .export_verified_blob("chunk", &key, invalid.len() as u64)
            .is_err());
        assert!(repo.confirm_raw_blobs("chunk", &[key]).is_err());
    }
}

#[test]
fn lengths_match_verbatim_exports_in_request_order() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), false).unwrap();
    let chunks = FsChunkStore::new(temp.path().join(".talos/store/chunks")).unwrap();
    let empty = chunks.put(b"").unwrap().hash;
    let short = chunks.put(b"short").unwrap().hash;
    let large = chunks.put(&vec![42; 3 << 20]).unwrap().hash;
    let legacy_data = vec![23; 1 << 20];
    let legacy = Hash::of_bytes(&legacy_data);
    let legacy_frame = [&[0_u8][..], &legacy_data].concat();
    repo.import_raw_blob("chunk", &legacy, &legacy_frame)
        .unwrap();
    let missing = Hash::of_bytes(b"absent");

    let keys = [large, missing, empty, legacy, short];
    let expected = keys.map(|key| {
        repo.export_raw_blob("chunk", &key)
            .ok()
            .map(|raw| raw.len() as u64)
    });
    assert_eq!(repo.stored_lengths("chunk", &keys).unwrap(), expected);
    assert_eq!(expected[1..], [None, Some(1), Some((1 << 20) + 1), Some(6)]);
    assert_eq!(repo.export_raw_blob("chunk", &large).unwrap()[0], 1);
    assert!(expected[0].unwrap() < 3 << 20);

    let objects = FsObjectStore::new(temp.path().join(".talos/store/objects")).unwrap();
    let empty = Hash::of_bytes(b"");
    repo.import_raw_blob("object", &empty, b"").unwrap();
    let object = objects.put(&vec!["sample"; 1000]).unwrap();
    assert_eq!(
        repo.stored_lengths("object", &[missing, empty, object])
            .unwrap(),
        [
            None,
            Some(0),
            Some(repo.export_raw_blob("object", &object).unwrap().len() as u64)
        ],
    );

    let sparse = Hash::of_bytes(b"sparse");
    let path = objects.object_path(&sparse);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let length = (1_u64 << 32) + 7;
    fs::File::create(path).unwrap().set_len(length).unwrap();
    assert_eq!(
        repo.stored_lengths("object", &[sparse]).unwrap(),
        [Some(length)]
    );
}

#[test]
fn length_lookup_checks_the_selected_layout_and_its_backing_file() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), false).unwrap();
    let objects = FsObjectStore::new(temp.path().join(".talos/store/objects")).unwrap();
    let index = SqliteIndex::open(&temp.path().join(".talos/index.sqlite")).unwrap();
    let content = Hash::of_bytes(b"aaaa");
    let whole = Layout::raw_cdc(
        content,
        4,
        vec![ChunkRef {
            hash: content,
            offset: 0,
            size: 4,
        }],
    );
    let half = Hash::of_bytes(b"aa");
    let split = Layout::raw_cdc(
        content,
        4,
        vec![
            ChunkRef {
                hash: half,
                offset: 0,
                size: 2,
            },
            ChunkRef {
                hash: half,
                offset: 2,
                size: 2,
            },
        ],
    );
    assert_eq!(repo.stored_lengths("layout", &[content]).unwrap(), [None]);
    let mut lengths = Vec::new();
    for layout in [&whole, &split] {
        let id = objects.put(layout).unwrap();
        index
            .upsert_layout(&content, layout.encoding_name(), &id, None)
            .unwrap();
        let expected = repo.export_raw_blob("layout", &content).unwrap().len() as u64;
        assert_eq!(
            repo.stored_lengths("layout", &[content]).unwrap(),
            [Some(expected)]
        );
        lengths.push(expected);
    }
    assert_ne!(lengths[0], lengths[1]);
    let selected = index.get_layout(&content).unwrap().unwrap().layout_id;
    fs::remove_file(objects.object_path(&selected)).unwrap();
    assert!(matches!(
        repo.stored_lengths("layout", &[content]),
        Err(TalosError::ObjectNotFound(id)) if id == selected.to_hex()
    ));
}

#[test]
fn batches_require_unique_keys_and_enforce_the_limit() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), false).unwrap();
    let hashes: Vec<_> = (0_u16..1025)
        .map(|value| Hash::of_bytes(&value.to_be_bytes()))
        .collect();
    assert_eq!(
        repo.stored_lengths("object", &hashes[..1024]).unwrap(),
        vec![None; 1024]
    );
    assert!(repo.stored_lengths("object", &hashes).is_err());
    assert!(repo.stored_lengths("object", &[hashes[0]; 2]).is_err());
    assert!(repo.stored_lengths("unknown", &[]).is_err());
}

#[cfg(unix)]
#[test]
fn missing_shards_are_distinct_from_unreadable_or_irregular_entries() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), false).unwrap();
    let chunks = FsChunkStore::new(temp.path().join(".talos/store/chunks")).unwrap();
    let id = chunks.put(b"data").unwrap().hash;
    let path = chunks.chunk_path(&id);
    let shard = path.parent().unwrap();
    let moved = temp.path().join("moved");
    fs::rename(shard, &moved).unwrap();
    assert_eq!(repo.stored_lengths("chunk", &[id]).unwrap(), [None]);
    symlink(temp.path().join("missing"), shard).unwrap();
    assert!(repo.stored_lengths("chunk", &[id]).is_err());
    fs::remove_file(shard).unwrap();
    fs::rename(moved, shard).unwrap();

    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::File::open(&path).is_ok();
    let lengths = repo.stored_lengths("chunk", &[id]);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    if readable {
        assert_eq!(lengths.unwrap(), [Some(5)]);
    } else {
        assert!(matches!(
            lengths,
            Err(TalosError::Io(error)) if error.kind() == std::io::ErrorKind::PermissionDenied
        ));
    }

    fs::rename(&path, temp.path().join("data")).unwrap();
    symlink(temp.path().join("data"), &path).unwrap();
    assert!(repo.stored_lengths("chunk", &[id]).is_err());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(repo.stored_lengths("chunk", &[id]).is_err());
}

struct RecordingRemote {
    remote: LocalFsRemote,
    reads: RefCell<Vec<String>>,
    confirmed: RefCell<Vec<String>>,
}

impl RemoteBackend for RecordingRemote {
    fn exists(&self, key: &str) -> Result<bool> {
        self.remote.exists(key)
    }

    fn get(&self, key: &str) -> Result<Vec<u8>> {
        self.reads.borrow_mut().push(key.to_owned());
        self.remote.get(key)
    }

    fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        self.remote.put(key, data)
    }

    fn confirm_all_for_publication(&self, keys: &[String]) -> Result<()> {
        self.confirmed.borrow_mut().extend_from_slice(keys);
        self.remote.confirm_all_for_publication(keys)
    }

    fn list_refs(&self) -> Result<BTreeMap<String, Hash>> {
        self.remote.list_refs()
    }

    fn get_ref(&self, name: &str) -> Result<Option<Hash>> {
        self.remote.get_ref(name)
    }

    fn supports_conditional_refs(&self) -> bool {
        true
    }

    fn compare_and_swap_ref(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
        actor: Option<&str>,
    ) -> Result<()> {
        self.remote
            .compare_and_swap_ref(name, expected, target, actor)
    }
}

#[test]
fn warm_native_transfers_count_legacy_bytes_and_still_confirm_reused_payloads() {
    let temp = tempfile::tempdir().unwrap();
    let source_dir = temp.path().join("source");
    let target_dir = temp.path().join("target");
    let source = TalosRepo::init(&source_dir, false).unwrap();
    let target = TalosRepo::init(&target_dir, false).unwrap();
    let remote = RecordingRemote {
        remote: LocalFsRemote::open_or_create(temp.path().join("remote")).unwrap(),
        reads: RefCell::default(),
        confirmed: RefCell::default(),
    };
    fs::write(source_dir.join("file.bin"), b"verify this payload").unwrap();
    source
        .add(&["file.bin".into()], &AddOptions::default())
        .unwrap();
    let tip = source
        .commit("base", Some("test"), ActorType::Human, vec![], None, vec![])
        .unwrap();
    let inventory = source.collect_sync_inventory("HEAD").unwrap();
    let legacy_bytes: u64 = [
        ("chunk", &inventory.chunks),
        ("layout", &inventory.layouts),
        ("object", &inventory.objects),
    ]
    .into_iter()
    .flat_map(|(kind, hashes)| hashes.iter().map(move |hash| (kind, hash)))
    .map(|(kind, hash)| source.export_raw_blob(kind, hash).unwrap().len() as u64)
    .sum();
    let layouts: Vec<_> = inventory.layouts.iter().map(layout_key).collect();

    let cold = push_to_backend(&source, &remote, "origin", "main").unwrap();
    assert_eq!(cold.bytes_transferred, legacy_bytes);
    let warm = push_to_backend(&source, &remote, "origin", "main").unwrap();
    assert_eq!(warm.bytes_deduplicated, legacy_bytes);
    assert_eq!(warm.bytes_transferred, 0);
    assert_eq!(warm.chunks_skipped, inventory.chunks.len());
    assert_eq!(warm.layouts_skipped, inventory.layouts.len());
    assert_eq!(warm.objects_skipped, inventory.objects.len());
    assert_eq!(*remote.reads.borrow(), layouts);

    let mut confirmed = layouts;
    confirmed.extend(inventory.chunks.iter().map(chunk_key));
    confirmed.extend(inventory.objects.iter().map(object_key));
    confirmed.sort();
    assert_eq!(*remote.confirmed.borrow(), confirmed);

    let cold = fetch_from_backend(&target, &remote, "origin", "main", false).unwrap();
    assert_eq!(cold.bytes_transferred, legacy_bytes);
    remote.reads.borrow_mut().clear();
    let warm = fetch_from_backend(&target, &remote, "origin", "main", false).unwrap();
    assert_eq!(warm.bytes_deduplicated, legacy_bytes);
    assert_eq!(warm.bytes_transferred, 0);
    assert_eq!(warm.chunks_skipped, inventory.chunks.len());
    assert_eq!(warm.layouts_skipped, inventory.layouts.len());
    assert_eq!(warm.objects_skipped, inventory.objects.len());
    assert!(remote.reads.borrow().is_empty());

    let chunks = FsChunkStore::new(target_dir.join(".talos/store/chunks")).unwrap();
    let id = inventory.chunks[0];
    let path = chunks.chunk_path(&id);
    let mut raw = fs::read(&path).unwrap();
    assert_eq!(raw[0], 0);
    raw[1] ^= 1;
    fs::write(&path, &raw).unwrap();
    assert_eq!(
        target.stored_lengths("chunk", &[id]).unwrap(),
        [Some(raw.len() as u64)]
    );
    assert!(matches!(
        fetch_from_backend(&target, &remote, "new-origin", "main", false),
        Err(TalosError::ChunkCorrupted { .. })
    ));
    assert_eq!(
        target.get_ref("refs/remotes/new-origin/main").unwrap(),
        None
    );
    assert_eq!(
        target.get_ref("refs/remotes/origin/main").unwrap(),
        Some(tip)
    );
}
