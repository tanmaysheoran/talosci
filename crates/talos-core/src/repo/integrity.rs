use super::*;
use crate::mesh::verify::{layout_order, scratch_root, LayoutOrder, LayoutVerifier};
mod metadata;

#[derive(Default, Serialize)]
pub struct IntegrityReport {
    objects: usize,
    layouts: usize,
    chunks: usize,
    pub errors: BTreeSet<String>,
    deferred: BTreeSet<String>,
}

struct Check {
    report: IntegrityReport,
    queue: Vec<(&'static str, Hash)>,
    contents: BTreeMap<Hash, (u64, Access)>,
    snapshots: BTreeMap<Hash, (Hash, Vec<Hash>)>,
    refs: BTreeMap<String, Hash>,
    has_local_branches: bool,
    local_snapshots: BTreeSet<Hash>,
    objects: FsObjectStore,
    chunks: FsChunkStore,
    lazy: BTreeSet<Hash>,
    eager: BTreeSet<Hash>,
    required: BTreeSet<Hash>,
    promises: Promises,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Orphan,
    Lazy,
    Eager,
    Required,
}

impl TalosRepo {
    /// Check stored content and connectivity without opening the writable repository engine.
    pub fn fsck(start: &Path) -> Result<IntegrityReport> {
        let mut root = start.canonicalize()?;
        if root.is_file() {
            root.pop();
        }
        while !root.join(TALOS_DIR).is_dir() {
            if !root.pop() {
                return Err(TalosError::RepoNotFound(start.to_path_buf()));
            }
        }
        let dir = root.join(TALOS_DIR);
        if dir.is_symlink() {
            return Err(TalosError::InvalidOperation(
                "symbolic link at .talos".into(),
            ));
        }
        let common = Self::worktree_common_dir(&dir)?;
        let lock = match File::open(common.join("write.lock")) {
            Ok(lock) => {
                fs2::FileExt::lock_shared(&lock)?;
                Some(lock)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let temporary = scratch_root(&[&root, common.parent().unwrap_or(&common)])?;
        let scratch = tempfile::tempdir_in(&temporary)?;
        fs::copy(common.join(INDEX_FILE), scratch.path().join(INDEX_FILE))?;
        let wal = format!("{INDEX_FILE}-wal");
        match fs::copy(common.join(&wal), scratch.path().join(wal)) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
        let mut index = SqliteIndex::open_read_only(&scratch.path().join(INDEX_FILE))?;
        let sql_check: String = index
            .connection()
            .query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        let mut check = Check {
            report: IntegrityReport::default(),
            queue: Vec::new(),
            contents: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            refs: BTreeMap::new(),
            has_local_branches: false,
            local_snapshots: BTreeSet::new(),
            objects: FsObjectStore::at(common.join("store/objects")),
            chunks: FsChunkStore::at(common.join("store/chunks")),
            lazy: BTreeSet::new(),
            eager: BTreeSet::new(),
            required: BTreeSet::new(),
            promises: Promises::read(&common)?,
        };
        if sql_check != "ok" {
            check.report.errors.insert(format!("index: {sql_check}"));
        }
        check.roots(&index, &RepoConfig::load(&common.join(CONFIG_FILE))?)?;
        check.workspace_roots(&index, &common)?;
        let linked = if metadata::table_exists(&index, "linked_worktrees")? {
            index.worktree_rows()?
        } else {
            Vec::new()
        };
        if common != dir && !linked.iter().any(|(_, path)| root == Path::new(path)) {
            check
                .report
                .errors
                .insert(format!("unregistered linked worktree '{}'", root.display()));
        }
        for (id, path) in linked {
            index.use_worktree(id);
            check.workspace_roots(&index, &Path::new(&path).join(TALOS_DIR))?;
        }
        index.use_worktree(0);
        let reconstruction = tempfile::tempdir_in(&temporary)?;
        check.graph(&index, reconstruction.path())?;
        reconstruction.close()?;
        drop(lock);
        Ok(check.report)
    }
}

impl Check {
    fn add(&mut self, kind: &'static str, ids: impl IntoIterator<Item = Hash>) {
        self.queue.extend(ids.into_iter().map(|id| (kind, id)));
    }

    fn note<T>(&mut self, label: impl std::fmt::Display, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.report.errors.insert(format!("{label}: {error}"));
                None
            }
        }
    }

    fn graph(&mut self, index: &SqliteIndex, scratch: &Path) -> Result<()> {
        let mut visited = BTreeSet::new();
        let mut objects = BTreeSet::new();
        for id in self.objects.list_all()? {
            self.add("", [id]);
            objects.insert(id);
        }
        self.report.objects = objects.len();
        while let Some((expected, id)) = self.queue.pop() {
            if !visited.insert((expected, id)) {
                continue;
            }
            let result = self.object(expected, id);
            self.note(format_args!("object {id}"), result);
        }
        let mut layouts = BTreeSet::new();
        let mut complete = BTreeMap::new();
        for row in index.list_layouts()? {
            layouts.insert(row.content_hash);
            let result = self.layout(&row);
            if let Some(Some(order)) =
                self.note(format_args!("layout {}", row.content_hash), result)
            {
                complete.insert((order, row.content_hash), row.layout_id);
            }
        }
        let source = self.chunks.clone();
        let mut verifier = LayoutVerifier::new(&source, scratch);
        for ((_, content), id) in complete {
            let result = self.objects.get(&id).and_then(|row| verifier.verify(&row));
            self.note(format_args!("layout {content}"), result);
        }
        drop(verifier);
        self.report.layouts = layouts.len();
        for id in self.contents.keys().filter(|id| !layouts.contains(id)) {
            self.report.errors.insert(format!("missing layout {id}"));
        }
        let mut chunks: BTreeSet<_> = self.chunks.list_all()?.into_iter().collect();
        chunks.extend(
            self.eager
                .iter()
                .chain(&self.lazy)
                .chain(&self.required)
                .copied(),
        );
        for id in chunks {
            if !self.chunks.exists(&id)
                && !self.required.contains(&id)
                && (self.promises.chunks.contains(&id)
                    || (!self.eager.contains(&id) && self.lazy.contains(&id)))
            {
                self.report.deferred.insert(format!("chunk {id}"));
            } else {
                let result = self.chunks.get(&id);
                self.note(format_args!("chunk {id}"), result);
                self.report.chunks += 1;
            }
        }
        Ok(())
    }

    fn object(&mut self, expected: &str, id: Hash) -> Result<()> {
        let value: serde_json::Value = self.objects.get(&id)?;
        let kind = value["type"].as_str().unwrap_or_default();
        if !expected.is_empty() && expected.split(':').next() != Some(kind) {
            return Err(TalosError::InvalidOperation(format!(
                "expected {expected}, found {kind}"
            )));
        }
        match kind {
            "snapshot" => {
                let snap: Snapshot = serde_json::from_value(value)?;
                let remote = expected == "snapshot:remote";
                if remote && self.local_snapshots.contains(&id) {
                    self.require_local_lazy_artifacts(&snap)?;
                }
                if self
                    .snapshots
                    .get(&id)
                    .is_some_and(|row| row.0 != snap.tree_id || row.1 != snap.parents)
                {
                    self.report.errors.insert(format!(
                        "snapshot {id}: index tree or parent order differs from stored object"
                    ));
                }
                for parent in snap.parents {
                    let held = self.objects.exists(&parent) && self.snapshots.contains_key(&parent);
                    if !held && self.promises.parent(&id, &parent) {
                        self.report
                            .deferred
                            .insert(format!("snapshot {parent} (parent of {id})"));
                    } else {
                        self.add(
                            if remote {
                                "snapshot:remote"
                            } else {
                                "snapshot"
                            },
                            [parent],
                        );
                    }
                }
                self.add(if remote { "tree:remote" } else { "tree" }, [snap.tree_id]);
                self.add("derivation", snap.derivations);
            }
            "tree" => {
                let tree: Tree = serde_json::from_value(value)?;
                let mut previous: Option<String> = None;
                for entry in tree.entries {
                    if previous.as_ref().is_some_and(|path| path >= &entry.path) {
                        self.report.errors.insert(format!(
                            "tree {id}: unordered or duplicate path {}",
                            entry.path
                        ));
                    }
                    previous = Some(entry.path);
                    let access = match (entry.hydration, expected) {
                        (Hydration::Eager, _) => "artifact",
                        (Hydration::Lazy, "tree:remote") => "artifact:lazy",
                        (Hydration::Lazy, _) => "artifact:local-lazy",
                    };
                    self.add(access, [entry.artifact_id]);
                }
            }
            "artifact" => {
                let art: Artifact = serde_json::from_value(value)?;
                let access = match expected {
                    "artifact:required" => Access::Required,
                    "artifact" => Access::Eager,
                    "artifact:lazy" => Access::Lazy,
                    _ => Access::Orphan,
                };
                let entry = self
                    .contents
                    .entry(art.content_hash)
                    .or_insert((art.size_bytes, access));
                if entry.0 != art.size_bytes {
                    return Err(TalosError::InvalidOperation(
                        "inconsistent artifact size".into(),
                    ));
                }
                entry.1 = entry.1.max(access);
            }
            "derivation" => {
                let deriv: Derivation = serde_json::from_value(value)?;
                self.add(
                    "artifact",
                    deriv
                        .inputs
                        .into_values()
                        .chain(deriv.outputs.into_values()),
                );
            }
            "layout" => {
                let layout: Layout = serde_json::from_value(value)?;
                layout.validate()?;
            }
            _ => {
                return Err(TalosError::InvalidOperation(format!(
                    "unknown object type '{kind}'"
                )))
            }
        }
        Ok(())
    }

    fn require_local_lazy_artifacts(&mut self, snapshot: &Snapshot) -> Result<()> {
        let tree: Tree = self.objects.get(&snapshot.tree_id)?;
        let previous = snapshot
            .parents
            .first()
            .map(|parent| {
                let parent: Snapshot = self.objects.get(parent)?;
                self.objects.get::<Tree>(&parent.tree_id)
            })
            .transpose()?;
        let previous = previous.as_ref().map(Tree::entry_map).unwrap_or_default();
        self.add(
            "artifact:required",
            tree.entries
                .iter()
                .filter(|entry| entry.hydration == Hydration::Lazy)
                .filter(|entry| {
                    previous
                        .get(entry.path.as_str())
                        .is_none_or(|prior| prior.artifact_id != entry.artifact_id)
                })
                .map(|entry| entry.artifact_id),
        );
        Ok(())
    }

    fn layout(&mut self, row: &crate::index::LayoutIndexRow) -> Result<Option<LayoutOrder>> {
        let layout: Layout = self.objects.get(&row.layout_id)?;
        layout.validate()?;
        let (size, access) = self
            .contents
            .get(&row.content_hash)
            .copied()
            .unwrap_or((layout.size_bytes, Access::Orphan));
        if layout.content_hash != row.content_hash
            || layout.encoding_name() != row.encoding
            || size != layout.size_bytes
        {
            return Err(TalosError::InvalidOperation(
                "layout index or artifact metadata mismatch".into(),
            ));
        }
        let mut missing = false;
        for chunk in layout.referenced_chunks() {
            if !self.chunks.exists(&chunk) {
                missing = true;
            }
            match access {
                Access::Lazy => self.lazy.insert(chunk),
                Access::Required => self.required.insert(chunk),
                Access::Eager | Access::Orphan => self.eager.insert(chunk),
            };
        }
        Ok((!missing).then(|| layout_order(&layout)))
    }
}
