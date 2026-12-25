use rusqlite::types::Value as SqlValue;

use super::*;
use crate::cas::durability::oracle::check_durable;
use crate::cas::durability::trace::{Action, Outcome, Record, Trace};
use crate::cas::durability::Event;

mod adapters;
mod barriers;
mod faults;
mod history;
mod ingest;
mod journal;
mod meshes;
mod partial;
mod publication;
mod remotes;
mod ssh;
mod transfer;
mod worktrees;

use faults::{
    assert_fault, failing, first, is_recorded, refuses_unconfirmed, sweep, synced_before,
    synced_while, traced,
};

const EIO: i32 = 5;

#[derive(Debug, Clone, PartialEq)]
struct State {
    index: BTreeMap<String, Vec<String>>,
    control: BTreeMap<String, Vec<u8>>,
    files: BTreeMap<String, Vec<u8>>,
}

pub(super) struct Site {
    root: PathBuf,
    _owner: Option<tempfile::TempDir>,
}

impl Site {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("work")).unwrap();
        TalosRepo::init(dir.path().join("work"), true).unwrap();
        Self::owned(dir)
    }

    fn with_history(files: &[(&str, &[u8])]) -> Self {
        let site = Self::new();
        site.commit(files, "base");
        site
    }

    fn owned(dir: tempfile::TempDir) -> Self {
        Self {
            root: dir.path().canonicalize().unwrap(),
            _owner: Some(dir),
        }
    }

    pub(super) fn at(root: PathBuf) -> Self {
        Self { root, _owner: None }
    }

    fn copy(&self) -> Self {
        let copy = Self::owned(tempfile::tempdir().unwrap());
        self.copy_to(&copy.root);
        copy
    }

    pub(super) fn copy_to(&self, to: &Path) {
        let from = &self.root;
        for entry in walkdir::WalkDir::new(from).min_depth(1) {
            let entry = entry.unwrap();
            let target = to.join(entry.path().strip_prefix(from).unwrap());
            if entry.file_type().is_dir() {
                fs::create_dir(target).unwrap();
            } else if entry.file_name() == "config.toml" {
                let text = fs::read_to_string(entry.path()).unwrap();
                let moved = text.replace(from.to_str().unwrap(), to.to_str().unwrap());
                fs::write(target, moved).unwrap();
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    pub(super) fn base(&self) -> PathBuf {
        self.root.clone()
    }

    pub(super) fn work(&self) -> PathBuf {
        self.base().join("work")
    }

    pub(super) fn repo(&self) -> TalosRepo {
        TalosRepo::open(self.work()).unwrap()
    }

    pub(super) fn write(&self, path: &str, bytes: &[u8]) {
        let file = self.work().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    pub(super) fn stage(&self, files: &[(&str, &[u8])]) {
        for (path, bytes) in files {
            self.write(path, bytes);
        }
        let paths: Vec<String> = files.iter().map(|(path, _)| path.to_string()).collect();
        self.repo().add(&paths, &AddOptions::default()).unwrap();
    }

    pub(super) fn commit(&self, files: &[(&str, &[u8])], message: &str) -> Hash {
        self.stage(files);
        commit(&self.repo(), message).unwrap()
    }

    fn state(&self) -> State {
        state(&self.repo())
    }

    fn recovered(&self) -> TalosRepo {
        let repo = self.repo();
        drop(repo.write_lock().unwrap());
        assert_explained(&repo);
        repo
    }
}

pub(super) fn commit(repo: &TalosRepo, message: &str) -> Result<Hash> {
    repo.commit(
        message,
        Some("Tester"),
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
}

pub(super) fn rows(repo: &TalosRepo, table: &str) -> Vec<String> {
    let db = repo.index.connection();
    let mut statement = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
    let columns = statement.column_count();
    let mut rows: Vec<String> = statement
        .query_map([], |row| {
            (0..columns)
                .map(|column| row.get::<_, SqlValue>(column))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .map(|row| format!("{:?}", row.unwrap()))
        .collect();
    rows.sort();
    rows
}

fn state(repo: &TalosRepo) -> State {
    let tables: Vec<String> = repo
        .index
        .connection()
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let control = ["HEAD", "MERGE_HEAD", "MERGE_STATE", "promises-v1.json"]
        .into_iter()
        .filter_map(|name| Some((name.into(), fs::read(repo.talos_dir.join(name)).ok()?)))
        .collect();
    let files = walkdir::WalkDir::new(&repo.root)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".talos")
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| {
            let name = entry.path().strip_prefix(&repo.root).unwrap();
            (
                name.to_string_lossy().into_owned(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect();
    State {
        index: tables
            .into_iter()
            .filter(|table| !table.contains("workspace_commit") && !table.starts_with("sqlite_"))
            .map(|table| (table.clone(), rows(repo, &table)))
            .collect(),
        control,
        files,
    }
}

fn references(repo: &TalosRepo, id: &Hash, promises: &Promises) -> Vec<Hash> {
    let value: serde_json::Value = repo.objects.get(id).unwrap();
    match value["type"].as_str().unwrap() {
        "snapshot" => {
            let snapshot: Snapshot = serde_json::from_value(value).unwrap();
            let parents = snapshot.parents.into_iter();
            parents
                .filter(|parent| !promises.parent(id, parent))
                .chain([snapshot.tree_id])
                .chain(snapshot.derivations)
                .collect()
        }
        "tree" => {
            let tree: Tree = serde_json::from_value(value).unwrap();
            tree.entries.iter().map(|entry| entry.artifact_id).collect()
        }
        "derivation" => {
            let record: Derivation = serde_json::from_value(value).unwrap();
            let outputs = record.outputs.into_values();
            record.inputs.into_values().chain(outputs).collect()
        }
        _ => Vec::new(),
    }
}

pub(super) fn protected_objects(repo: &TalosRepo, promises: &Promises) -> BTreeSet<Hash> {
    let refs = repo.index.list_refs(None).unwrap();
    let stashes = repo.stash_list().unwrap();
    let staged = repo.index.list_staging().unwrap();
    let mut pending: Vec<Hash> = refs.iter().map(|row| row.target_snapshot_id).collect();
    pending.extend(repo.read_head().unwrap().1);
    pending.extend(staged.iter().filter_map(|row| row.artifact_id));
    pending.extend(stashes.iter().flat_map(|stash| {
        let stash = serde_json::to_value(stash).unwrap();
        ["base", "staged", "workspace"]
            .map(|key| Hash::from_hex(stash[key].as_str().unwrap()).unwrap())
    }));
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if seen.insert(id) {
            pending.extend(references(repo, &id, promises));
        }
    }
    seen
}

fn assert_explained(repo: &TalosRepo) {
    assert_eq!(
        TalosRepo::fsck(&repo.root).unwrap().errors,
        loose_references(repo)
    );
}

pub(super) fn loose_references(repo: &TalosRepo) -> BTreeSet<String> {
    let promises = repo.promises().unwrap();
    let protected = protected_objects(repo, &promises);
    for content in protected.iter().filter_map(|id| repo.get_artifact(id).ok()) {
        repo.load_layout(&content.content_hash).unwrap();
    }
    let mut loose = BTreeSet::new();
    for id in repo.objects.list_all().unwrap() {
        if protected.contains(&id) {
            continue;
        }
        for absent in references(repo, &id, &promises) {
            if !repo.objects.exists(&absent) {
                loose.insert(format!("object {absent}: object not found: {absent}"));
            }
        }
        if let Ok(artifact) = repo.get_artifact(&id) {
            let content = artifact.content_hash;
            if repo.index.get_layout(&content).unwrap().is_none() {
                loose.insert(format!("missing layout {content}"));
            }
        }
    }
    loose
}

pub(super) fn within(path: &Path, area: &str) -> bool {
    path.to_string_lossy().contains(&format!("/{area}/"))
}

pub(super) fn completed(records: &[Record], event: Event) -> bool {
    records
        .iter()
        .any(|record| record.event == event && record.outcome == Outcome::Succeeded)
}

pub(super) fn attempted(records: &[Record], event: Event) -> bool {
    records.iter().any(|record| record.event == event)
}

fn assert_ordered(records: &[Record], repo: &TalosRepo, used: Event) {
    for (area, root) in [
        ("store/chunks", repo.common_dir.join("store/chunks")),
        ("store/objects", repo.common_dir.join("store/objects")),
    ] {
        let files: BTreeSet<&PathBuf> = records
            .iter()
            .filter(|record| record.event == Event::Install && within(&record.path, area))
            .map(|record| &record.path)
            .collect();
        for file in files {
            check_durable(records, &root, file, |record| record.event == used)
                .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        }
    }
}

fn noise(seed: u8, len: usize) -> Vec<u8> {
    let mut reader = blake3::Hasher::new().update(&[seed]).finalize_xof();
    let mut bytes = vec![0; len];
    reader.fill(&mut bytes);
    bytes
}

pub(super) fn receipt(input: Hash, output: Hash) -> Derivation {
    Derivation {
        obj_type: "derivation".into(),
        derivation_key: Hash::of_bytes(b"key"),
        stage: "mesh".into(),
        profile: "fast".into(),
        inputs: BTreeMap::from([("in".into(), input)]),
        params: serde_json::json!({}),
        solver: SolverRef {
            name: "solver".into(),
            version: "1".into(),
            digest: "digest".into(),
        },
        outputs: BTreeMap::from([("out".into(), output)]),
        metrics: serde_json::json!({}),
        compute: ComputeStats::default(),
        actor: Actor {
            actor_type: ActorType::Human,
            id: "tester".into(),
        },
        created_at: "2026-01-01T00:00:00Z".into(),
    }
}
