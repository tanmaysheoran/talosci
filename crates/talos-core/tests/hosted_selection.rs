use std::collections::BTreeMap;
use std::fs;

use serde_json::{json, Value};
use talos_core::cas::{serialize_canonical, ChunkRef, Hash, Layout};
use talos_core::objects::{
    Actor, ActorType, ComputeStats, Derivation, GateSummary, Snapshot, SolverRef,
};
use talos_core::remote::{
    chunk_key, layout_key, object_key, LocalFsRemote, RemoteBackend, SyncReport,
};
use talos_core::repo::{
    Acquisition, AcquisitionLimits, AcquisitionRequest, AcquisitionSelection, AcquisitionSpec,
    AddOptions, BlobKey, BlobKind, TalosRepo,
};
use talos_core::{Result, TalosError};

const TRACKING: &str = "refs/remotes/origin/main";

struct Site {
    temp: tempfile::TempDir,
    source: TalosRepo,
    remote: LocalFsRemote,
    first: Hash,
}

fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 56) as u8
        })
        .collect()
}

impl Site {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("source");
        let mut source = TalosRepo::init(&root, false).unwrap();
        let place = temp.path().join("remote");
        let remote = LocalFsRemote::open_or_create(&place).unwrap();
        source
            .remote_add("origin", place.to_str().unwrap(), None, None)
            .unwrap();
        fs::write(root.join("mesh.bin"), noise(1, 90_000)).unwrap();
        fs::write(root.join("note.txt"), b"wing").unwrap();
        let added = source
            .add(
                &["mesh.bin".into(), "note.txt".into()],
                &AddOptions::default(),
            )
            .unwrap();
        let mesh = added.iter().find(|row| row.path == "mesh.bin").unwrap();
        let input = mesh.artifact_id;
        let first = commit(&source, "first", vec![]);

        let inputs = BTreeMap::from([("mesh".to_owned(), input)]);
        let params = json!({});
        let derivation = Derivation {
            obj_type: "derivation".into(),
            derivation_key: Derivation::compute_key("aero", &inputs, &params, "digest"),
            stage: "aero".into(),
            profile: "fast".into(),
            outputs: inputs.clone(),
            inputs,
            params,
            solver: SolverRef {
                name: "solver".into(),
                version: "1".into(),
                digest: "digest".into(),
            },
            metrics: json!({}),
            compute: ComputeStats::default(),
            actor: Actor {
                actor_type: ActorType::Human,
                id: "test".into(),
            },
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let derivation = source.record_derivation(&derivation).unwrap();
        fs::write(root.join("mesh.bin"), noise(2, 90_000)).unwrap();
        fs::write(root.join("shared.bin"), noise(2, 90_000)).unwrap();
        fs::write(root.join("lazy.bin"), noise(3, 90_000)).unwrap();
        source
            .add(&["mesh.bin".into()], &AddOptions::default())
            .unwrap();
        let lazy = AddOptions {
            lazy: true,
            ..AddOptions::default()
        };
        source
            .add(&["shared.bin".into(), "lazy.bin".into()], &lazy)
            .unwrap();
        commit(&source, "second", vec![derivation]);
        let site = Self {
            temp,
            source,
            remote,
            first,
        };
        site.revise("third");
        site.push("main");
        site
    }

    fn revise(&self, text: &str) -> Hash {
        fs::write(self.source.root().join("note.txt"), text).unwrap();
        self.source
            .add(&["note.txt".into()], &AddOptions::default())
            .unwrap();
        commit(&self.source, text, vec![])
    }

    fn push(&self, branch: &str) {
        self.source
            .push_local_remote("origin", Some(branch))
            .unwrap();
    }

    fn receiver(&self, name: &str) -> TalosRepo {
        let mut repo = TalosRepo::init(self.temp.path().join(name), false).unwrap();
        let url = self.remote.root().to_str().unwrap();
        repo.remote_add("origin", url, None, None).unwrap();
        repo
    }

    fn pair(&self) -> (TalosRepo, TalosRepo) {
        (self.receiver("native"), self.receiver("paged"))
    }

    fn start(
        &self,
        repo: &TalosRepo,
        branch: &str,
        selection: AcquisitionSelection,
    ) -> Result<Acquisition> {
        let tracking = format!("refs/remotes/origin/{branch}");
        let expected = repo.get_ref(&tracking)?;
        let deepening = matches!(
            selection,
            AcquisitionSelection::Deepen { .. } | AcquisitionSelection::Unshallow { .. }
        );
        let observed = self.remote.get_ref(&format!("refs/heads/{branch}"))?;
        repo.start_acquisition(AcquisitionSpec {
            remote: "origin".into(),
            branch: branch.into(),
            expected,
            target: expected.filter(|_| deepening).or(observed).unwrap(),
            selection,
            limits: AcquisitionLimits::default(),
        })
    }

    fn fetch(
        &self,
        repo: &TalosRepo,
        branch: &str,
        selection: AcquisitionSelection,
        page: usize,
    ) -> Result<SyncReport> {
        let mut acquisition = self.start(repo, branch, selection)?;
        self.supply(repo, &mut acquisition, page)?;
        acquisition.finish(repo)
    }

    fn supply(&self, repo: &TalosRepo, transfer: &mut Acquisition, page: usize) -> Result<()> {
        loop {
            match transfer.next_requests(repo)? {
                AcquisitionRequest::Probe(keys) => {
                    let paths = keys.iter().map(path);
                    let present: Result<Vec<_>> =
                        paths.map(|key| self.remote.exists(&key)).collect();
                    transfer.accept_probe(repo, &present?)?;
                }
                AcquisitionRequest::Read(keys) => {
                    let keys = &keys[..page.min(keys.len())];
                    let bodies = self.bodies(keys)?;
                    transfer.accept_page(repo, &records(keys, &bodies))?;
                }
                AcquisitionRequest::Ready => return Ok(()),
            }
        }
    }

    fn bodies(&self, keys: &[BlobKey]) -> Result<Vec<Vec<u8>>> {
        keys.iter().map(|key| self.remote.get(&path(key))).collect()
    }

    fn compare(&self, native: &TalosRepo, paged: &TalosRepo, selection: AcquisitionSelection) {
        self.compare_branch(native, paged, "main", selection);
    }

    fn compare_branch(
        &self,
        native: &TalosRepo,
        paged: &TalosRepo,
        branch: &str,
        selection: AcquisitionSelection,
    ) {
        let subset =
            |depth, filter, deepen| native.fetch_subset("origin", branch, depth, filter, deepen);
        let expected = match selection.clone() {
            AcquisitionSelection::Full { lazy } => {
                native.fetch_local_remote("origin", Some(branch), lazy)
            }
            AcquisitionSelection::Subset { depth, blobless } => subset(depth, blobless, false),
            AcquisitionSelection::Deepen { depth, blobless } => subset(Some(depth), blobless, true),
            AcquisitionSelection::Unshallow { blobless } => subset(None, blobless, true),
        };
        let actual = self.fetch(paged, branch, selection.clone(), 3).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected.unwrap()).unwrap(),
            "report for {selection:?}"
        );
        assert_eq!(state(paged), state(native), "state after {selection:?}");
    }
}

fn commit(repo: &TalosRepo, message: &str, derivations: Vec<Hash>) -> Hash {
    repo.commit(
        message,
        Some("test"),
        ActorType::Human,
        derivations,
        None,
        vec![],
    )
    .unwrap()
}

fn path(key: &BlobKey) -> String {
    match key.kind {
        BlobKind::Object => object_key(&key.hash),
        BlobKind::Layout => layout_key(&key.hash),
        BlobKind::Chunk => chunk_key(&key.hash),
    }
}

fn records<'a>(keys: &[BlobKey], bodies: &'a [Vec<u8>]) -> Vec<(BlobKey, &'a [u8])> {
    keys.iter()
        .copied()
        .zip(bodies.iter().map(Vec::as_slice))
        .collect()
}

fn sorted(mut hashes: Vec<Hash>) -> Vec<Hash> {
    hashes.sort();
    hashes
}

fn promises(repo: &TalosRepo) -> Value {
    match fs::read(repo.talos_dir().join("promises-v1.json")) {
        Ok(raw) => serde_json::from_slice(&raw).unwrap(),
        Err(_) => Value::Null,
    }
}

fn state(repo: &TalosRepo) -> Value {
    let index = repo.index();
    let layouts: BTreeMap<_, _> = index
        .list_layouts()
        .unwrap()
        .into_iter()
        .map(|row| (row.content_hash.to_hex(), row.layout_id))
        .collect();
    json!({
        "chunks": sorted(repo.chunks().list_all().unwrap()),
        "objects": sorted(repo.objects().list_all().unwrap()),
        "snapshots": sorted(index.list_snapshot_ids().unwrap()),
        "derivations": sorted(index.list_derivation_ids().unwrap()),
        "layouts": layouts,
        "tracking": repo.remote_tracking_refs("origin").unwrap(),
        "promises": promises(repo),
    })
}

fn full() -> AcquisitionSelection {
    AcquisitionSelection::Full { lazy: false }
}

fn subset(depth: Option<usize>, blobless: bool) -> AcquisitionSelection {
    AcquisitionSelection::Subset { depth, blobless }
}

#[test]
fn every_selection_matches_the_native_selector_cold_and_warm() {
    let site = Site::new();
    let cases = [
        full(),
        AcquisitionSelection::Full { lazy: true },
        subset(None, false),
        subset(Some(1), false),
        subset(Some(2), true),
        subset(None, true),
    ];
    for (position, selection) in cases.into_iter().enumerate() {
        let native = site.receiver(&format!("native-{position}"));
        let paged = site.receiver(&format!("paged-{position}"));
        site.compare(&native, &paged, selection.clone());
        site.compare(&native, &paged, selection);
        site.compare(&native, &paged, full());
        for (name, bytes) in [("mesh.bin", 2), ("shared.bin", 2), ("lazy.bin", 3)] {
            assert_eq!(
                paged.read_snapshot_file(TRACKING, name).unwrap(),
                noise(bytes, 90_000)
            );
        }
        assert_eq!(
            paged.read_snapshot_file(TRACKING, "note.txt").unwrap(),
            b"third"
        );
    }
}

#[test]
fn deepening_extends_the_recorded_tip_after_the_server_moves() {
    let site = Site::new();
    let (native, paged) = site.pair();
    site.compare(&native, &paged, subset(Some(1), true));
    let tracked = paged.get_ref(TRACKING).unwrap().unwrap();
    let moved = site.revise("fourth");
    site.push("main");
    let deepen = AcquisitionSelection::Deepen {
        depth: 1,
        blobless: false,
    };
    site.compare(&native, &paged, deepen);
    assert_eq!(paged.get_ref(TRACKING).unwrap(), Some(tracked));
    assert_eq!(promises(&paged)["depth"][TRACKING], 2);
    assert_eq!(promises(&paged)["filtered"], json!([TRACKING]));
    let unshallow = AcquisitionSelection::Unshallow { blobless: false };
    site.compare(&native, &paged, unshallow);
    assert_eq!(paged.get_ref(TRACKING).unwrap(), Some(tracked));
    assert_eq!(promises(&paged)["parents"], json!({}));
    assert_eq!(promises(&paged)["chunks"], json!([]));
    assert_ne!(tracked, moved);
    assert_eq!(paged.log(Some(TRACKING), 0).unwrap().len(), 3);
}

#[test]
fn a_diamond_uses_the_shortest_path_to_every_ancestor() {
    let site = Site::new();
    let (_, base) = site.source.get_snapshot("main").unwrap();
    let publish = |message: &str, parents: Vec<Hash>| {
        let snapshot = Snapshot {
            message: message.into(),
            parents,
            derivations: vec![],
            gate_summary: GateSummary::default(),
            ..base.clone()
        };
        let (id, raw) = serialize_canonical(&snapshot).unwrap();
        site.remote.put(&object_key(&id), &raw).unwrap();
        id
    };
    let root = publish("root", vec![]);
    let join = publish("join", vec![root]);
    let inner = publish("inner", vec![join]);
    let outer = publish("outer", vec![inner]);
    let tip = publish("tip", vec![outer, join]);
    site.remote
        .compare_and_swap_ref("refs/heads/diamond", None, &tip, None)
        .unwrap();
    let selected = [
        vec![tip],
        vec![tip, outer, join],
        vec![tip, outer, join, inner, root],
    ];
    for (depth, expected) in (1..).zip(selected) {
        let native = site.receiver(&format!("native-{depth}"));
        let paged = site.receiver(&format!("paged-{depth}"));
        site.compare_branch(&native, &paged, "diamond", subset(Some(depth), false));
        assert_eq!(
            sorted(paged.index().list_snapshot_ids().unwrap()),
            sorted(expected)
        );
        let (_, stored) = paged.get_snapshot(&tip.to_hex()).unwrap();
        assert_eq!(stored.parents, [outer, join]);
        if depth == 2 {
            let mut omitted = BTreeMap::new();
            omitted.insert(outer.to_hex(), vec![inner]);
            omitted.insert(join.to_hex(), vec![root]);
            assert_eq!(promises(&paged)["parents"], json!(omitted));
        }
    }
}

fn split_note() -> (Layout, [(Hash, Vec<u8>); 2]) {
    let halves = [b"wi", b"ng"].map(|half| {
        let framed = [&[0_u8][..], half].concat();
        (Hash::of_bytes(half), framed)
    });
    let chunks = halves.iter().zip([0, 2]);
    let chunks = chunks
        .map(|((hash, _), offset)| ChunkRef {
            hash: *hash,
            offset,
            size: 2,
        })
        .collect();
    (Layout::raw_cdc(Hash::of_bytes(b"wing"), 4, chunks), halves)
}

#[test]
fn local_layouts_survive_only_when_their_chunks_can_be_completed() {
    for available in [false, true] {
        let site = Site::new();
        let (native, paged) = site.pair();
        let (layout, halves) = split_note();
        let mut local = Hash::ZERO;
        for repo in [&native, &paged] {
            local = repo.objects().put(&layout).unwrap();
            repo.index()
                .upsert_layout(&layout.content_hash, layout.encoding_name(), &local, None)
                .unwrap();
        }
        if available {
            for (hash, framed) in &halves {
                site.remote.put(&chunk_key(hash), framed).unwrap();
            }
        }
        site.compare(&native, &paged, full());
        let row = paged.index().get_layout(&layout.content_hash).unwrap();
        assert_eq!(row.unwrap().layout_id == local, available);
        assert_eq!(
            paged
                .read_snapshot_file(&site.first.to_hex(), "note.txt")
                .unwrap(),
            b"wing"
        );
    }
}

#[test]
fn a_failed_page_is_terminal_and_a_retry_matches_the_native_state() {
    let site = Site::new();
    let (native, paged) = site.pair();
    let mut transfer = site.start(&paged, "main", subset(Some(1), false)).unwrap();
    assert!(transfer.next_requests(&native).is_err());
    loop {
        let AcquisitionRequest::Read(keys) = transfer.next_requests(&paged).unwrap() else {
            panic!("a cold transfer reads until its chunks arrive");
        };
        let mut bodies = site.bodies(&keys).unwrap();
        if keys[0].kind == BlobKind::Chunk {
            let last = bodies.last_mut().unwrap();
            let end = last.len() - 1;
            last[end] ^= 1;
            assert!(matches!(
                transfer.accept_page(&paged, &records(&keys, &bodies)),
                Err(TalosError::ChunkCorrupted { .. })
            ));
            break;
        }
        transfer
            .accept_page(&paged, &records(&keys, &bodies))
            .unwrap();
    }
    assert!(transfer.next_requests(&paged).is_err());
    assert!(transfer.finish(&paged).is_err());
    assert_eq!(paged.get_ref(TRACKING).unwrap(), None);
    assert!(paged.index().list_layouts().unwrap().is_empty());
    assert!(paged.index().list_snapshot_ids().unwrap().is_empty());

    let retry = site
        .fetch(&paged, "main", subset(Some(1), false), 512)
        .unwrap();
    let control = native
        .fetch_subset("origin", "main", Some(1), false, false)
        .unwrap();
    assert!(retry.chunks_skipped > 0);
    assert_eq!(
        retry.chunks_transferred + retry.chunks_skipped,
        control.chunks_transferred
    );
    assert_eq!(state(&paged), state(&native));
}

#[test]
fn stale_tracking_or_promises_block_publication() {
    let site = Site::new();
    site.source.branch_create("side", Some("HEAD~1")).unwrap();
    site.push("side");
    let paged = site.receiver("paged");
    let mut transfer = site.start(&paged, "main", full()).unwrap();
    site.supply(&paged, &mut transfer, 512).unwrap();
    paged
        .fetch_local_remote("origin", Some("main"), false)
        .unwrap();
    let error = transfer.finish(&paged).unwrap_err().to_string();
    assert!(error.contains("changed during fetch"), "{error}");

    let other = site.receiver("other");
    let mut transfer = site.start(&other, "main", subset(None, true)).unwrap();
    site.supply(&other, &mut transfer, 512).unwrap();
    other
        .fetch_subset("origin", "side", Some(1), true, false)
        .unwrap();
    let before = state(&other);
    let error = transfer.finish(&other).unwrap_err().to_string();
    assert!(error.contains("deferred history changed"), "{error}");
    assert_eq!(state(&other), before);
    assert_eq!(other.get_ref(TRACKING).unwrap(), None);
}

#[test]
fn an_index_failure_leaves_saved_promises_and_can_be_retried() {
    let site = Site::new();
    let (native, paged) = site.pair();
    let mut transfer = site.start(&paged, "main", subset(Some(1), true)).unwrap();
    site.supply(&paged, &mut transfer, 512).unwrap();
    let database = rusqlite::Connection::open(paged.talos_dir().join("index.sqlite")).unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER stop BEFORE INSERT ON snapshots BEGIN SELECT RAISE(ABORT, 'stop'); END",
        )
        .unwrap();
    assert!(transfer.finish(&paged).is_err());
    assert_eq!(paged.get_ref(TRACKING).unwrap(), None);
    assert!(paged.index().list_snapshot_ids().unwrap().is_empty());
    let promised = promises(&paged)["chunks"].clone();
    for row in paged.index().list_layouts().unwrap() {
        let layout = paged.load_layout(&row.content_hash).unwrap();
        for chunk in layout.referenced_chunks() {
            assert!(
                paged.has_raw_blob("chunk", &chunk).unwrap()
                    || promised.as_array().unwrap().contains(&json!(chunk))
            );
        }
    }
    database.execute_batch("DROP TRIGGER stop").unwrap();
    site.fetch(&paged, "main", subset(Some(1), true), 512)
        .unwrap();
    native
        .fetch_subset("origin", "main", Some(1), true, false)
        .unwrap();
    assert_eq!(state(&paged), state(&native));
}

#[test]
fn corrupt_reused_bytes_and_missing_payloads_block_success() {
    let site = Site::new();
    for (name, remove) in [("corrupt", false), ("missing", true)] {
        let paged = site.receiver(name);
        let mut transfer = site.start(&paged, "main", full()).unwrap();
        site.supply(&paged, &mut transfer, 512).unwrap();
        let chunk = paged.chunks().list_all().unwrap()[0];
        let file = paged.chunks().chunk_path(&chunk);
        if remove {
            fs::remove_file(&file).unwrap();
        } else {
            let mut raw = fs::read(&file).unwrap();
            let end = raw.len() - 1;
            raw[end] ^= 1;
            fs::write(&file, raw).unwrap();
        }
        let error = transfer.finish(&paged).unwrap_err();
        match error {
            TalosError::ChunkNotFound(id) if remove => assert_eq!(id, chunk.to_hex()),
            TalosError::ChunkCorrupted { expected, .. } if !remove => {
                assert_eq!(expected, chunk.to_hex());
            }
            other => panic!("unexpected failure: {other}"),
        }
        assert_eq!(paged.get_ref(TRACKING).unwrap(), None);
        assert!(paged.index().list_snapshot_ids().unwrap().is_empty());
    }
}

#[test]
fn a_concurrently_completed_parent_retires_its_promise() {
    let site = Site::new();
    let (native, paged) = site.pair();
    site.compare(&native, &paged, subset(Some(1), false));
    assert_ne!(promises(&paged)["parents"], json!({}));
    let mut transfer = site.start(&paged, "main", subset(Some(1), false)).unwrap();
    site.supply(&paged, &mut transfer, 512).unwrap();
    for repo in [&native, &paged] {
        repo.fetch_local_remote("origin", Some("main"), false)
            .unwrap();
    }
    transfer.finish(&paged).unwrap();
    native
        .fetch_subset("origin", "main", Some(1), false, false)
        .unwrap();
    assert_eq!(promises(&paged)["parents"], json!({}));
    assert_eq!(state(&paged), state(&native));
}
