use super::file_mode;
use super::*;
use crate::cas::durability::{checkpoint, Event};
use rusqlite::TransactionBehavior;
use std::io::ErrorKind;

const STATE: &[&str] = &[
    HEAD_FILE,
    MERGE_HEAD_FILE,
    "MERGE_STATE",
    "SEQUENCER",
    "SPARSE",
    "REBASE_BRANCH",
    "GRAPH_REBASE",
    "BISECT",
];

#[derive(Serialize, Deserialize)]
struct Change {
    path: String,
    before: Option<Hash>,
    after: Option<Hash>,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    changes: Vec<Change>,
    state: BTreeMap<String, Option<String>>,
}

pub(in crate::repo) struct Workspace<'a> {
    repo: &'a TalosRepo,
    dir: PathBuf,
    journal: Journal,
    planned_removals: HashSet<String>,
    decoder: PolyMeshDecoder,
}

fn sync_surviving_directories(root: &Path, changed: &BTreeSet<PathBuf>) -> Result<()> {
    let mut surviving = BTreeSet::new();
    for path in changed {
        let parent = path.parent().unwrap().strip_prefix(root).unwrap();
        let mut dir = root.to_path_buf();
        surviving.insert(dir.clone());
        for part in parent.components() {
            dir.push(part);
            if surviving.contains(&dir) {
                continue;
            }
            match fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() => surviving.insert(dir.clone()),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            };
        }
    }
    surviving
        .iter()
        .rev()
        .map(PathBuf::as_path)
        .try_for_each(durability::sync_directory)
}

fn external_edit(path: &str, dir: &Path) -> TalosError {
    TalosError::InvalidOperation(format!(
        "external edit at {path}; move it aside before reopening. Recovery files in {}",
        dir.display()
    ))
}

fn blocking_file_prefix(root: &Path, rel: &str) -> Result<Option<String>> {
    let mut path = root.to_path_buf();
    let mut prefix = String::new();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        path.push(part);
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_dir() => return Ok(Some(prefix)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            _ => {}
        }
    }
    Ok(None)
}

fn read_if_file(root: &Path, rel: &str, path: &Path) -> Result<Option<Hash>> {
    if blocking_file_prefix(root, rel)?.is_some() {
        return Ok(None);
    }
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() || m.is_symlink() => {
            let mode = file_mode::mode(&m)?;
            Ok(Some(file_mode::fingerprint(
                file_mode::content_hash(path, mode)?,
                mode,
            )))
        }
        Ok(_) => Err(TalosError::InvalidOperation(format!(
            "unsafe workspace path {}",
            path.display()
        ))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl TalosRepo {
    pub(in crate::repo) fn checked_file(&self, rel: &str) -> Result<PathBuf> {
        self.checked_path(rel, false)
    }

    pub(in crate::repo) fn checked_leaf(&self, rel: &str) -> Result<PathBuf> {
        self.checked_path(rel, true)
    }

    fn checked_path(&self, rel: &str, link_leaf: bool) -> Result<PathBuf> {
        if self.normalize_rel_path(rel)? != rel
            || rel
                .split('/')
                .any(|s| s.eq_ignore_ascii_case(".talos") || s.eq_ignore_ascii_case(".git"))
        {
            return Err(TalosError::InvalidOperation(format!(
                "unsafe workspace path {rel}"
            )));
        }
        let mut path = self.root.clone();
        let mut check = true;
        let mut components = rel.split('/').peekable();
        while let Some(component) = components.next() {
            path.push(component);
            if !check {
                continue;
            }
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_symlink() && !(link_leaf && components.peek().is_none()) => {
                    return Err(TalosError::InvalidOperation(format!(
                        "symbolic link in {rel}"
                    )))
                }
                Ok(meta) if !meta.is_dir() => check = false,
                Err(e) if e.kind() == ErrorKind::NotFound => check = false,
                Err(e) => return Err(e.into()),
                _ => {}
            }
        }
        Ok(path)
    }

    pub(in crate::repo) fn write_lock(&self) -> Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.common_dir.join("write.lock"))?;
        fs2::FileExt::lock_exclusive(&file)?;
        if self.index.workspace_id() != 0
            && !self
                .index
                .worktree_rows()?
                .iter()
                .any(|(id, _)| *id == self.index.workspace_id())
        {
            return Err(TalosError::InvalidOperation(
                "unregistered linked worktree".into(),
            ));
        }
        self.recover_workspace()?;
        Ok(file)
    }

    fn recover_workspace(&self) -> Result<()> {
        let dir = self.talos_dir.join("transition");
        if !dir.try_exists()? {
            return Ok(());
        }
        let manifest = dir.join("journal.json");
        if manifest.try_exists()? {
            let committed: bool = self.index.connection().query_row(
                &self
                    .index
                    .local_sql("SELECT EXISTS(SELECT 1 FROM {workspace_commit})"),
                [],
                |row| row.get(0),
            )?;
            if !committed {
                let journal: Journal = serde_json::from_slice(&fs::read(&manifest)?)?;
                let original_dirs: BTreeSet<&Path> = journal
                    .changes
                    .iter()
                    .filter(|change| change.before.is_some() && change.after.is_none())
                    .flat_map(|change| Path::new(&change.path).ancestors().skip(1))
                    .collect();
                let mut removals = Vec::new();
                for (i, change) in journal.changes.iter().enumerate().rev() {
                    let backup = dir.join(format!("old-{i}"));
                    if change.after.is_none()
                        || (change.before.is_some() && !file_mode::present(&backup)?)
                    {
                        continue;
                    }
                    let path = self.checked_leaf(&change.path)?;
                    if change.before.is_none()
                        && original_dirs.contains(Path::new(&change.path))
                        && fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir())
                    {
                        continue;
                    }
                    let current = read_if_file(&self.root, &change.path, &path)
                        .map_err(|_| external_edit(&change.path, &dir))?;
                    if current.is_some()
                        && current == change.before
                        && file_mode::same_node(&path, &backup)?
                    {
                        continue;
                    }
                    let prepared = dir.join(format!("new-{i}"));
                    if current.is_some()
                        && (current != change.after
                            || !file_mode::present(&prepared)?
                            || !file_mode::same_node(&path, &prepared)?)
                    {
                        return Err(external_edit(&change.path, &dir));
                    }
                    if current.is_some() {
                        removals.push((path, change.before.is_none()));
                    }
                }
                for (path, prune) in removals {
                    fs::remove_file(&path)?;
                    if prune {
                        prune_empty_parents(&path, &self.root);
                    }
                }
                for (i, change) in journal.changes.iter().enumerate().rev() {
                    let name = format!("old-{i}");
                    let backup = dir.join(&name);
                    if !file_mode::present(&backup)? {
                        continue;
                    }
                    let path = self.checked_leaf(&change.path)?;
                    if file_mode::present(&path)? {
                        if file_mode::same_node(&path, &backup)?
                            && read_if_file(&self.root, &change.path, &path)? == change.before
                        {
                            continue;
                        }
                        return Err(external_edit(&change.path, &dir));
                    }
                    if read_if_file(&dir, &name, &backup)? != change.before {
                        return Err(TalosError::InvalidOperation(format!(
                            "backup for {} changed at {}",
                            change.path,
                            backup.display()
                        )));
                    }
                    if let Some(parent) = path.parent() {
                        durability::create_dir_all_durable(&self.root, parent)?;
                    }
                    fs::hard_link(backup, &path).map_err(|error| match error.kind() {
                        ErrorKind::AlreadyExists => external_edit(&change.path, &dir),
                        _ => error.into(),
                    })?;
                }
                let changed = journal
                    .changes
                    .iter()
                    .map(|change| self.checked_leaf(&change.path))
                    .collect::<Result<BTreeSet<_>>>()?;
                sync_surviving_directories(&self.root, &changed)?;
                for name in STATE {
                    let path = self.talos_dir.join(name);
                    match journal.state.get(*name) {
                        Some(Some(data)) => atomic_write(&path, data.as_bytes())?,
                        Some(None) if path.try_exists()? => fs::remove_file(path)?,
                        _ => {}
                    }
                }
                durability::sync_directory(&self.talos_dir)?;
            }
        }
        let retired = tempfile::tempdir_in(&self.talos_dir)?;
        fs::rename(&dir, retired.path().join("done"))?;
        durability::sync_directory(&self.talos_dir)?;
        retired.close()?;
        Ok(())
    }

    pub(in crate::repo) fn transition<T>(
        &self,
        run: impl FnOnce(&mut Workspace<'_>) -> Result<T>,
    ) -> Result<T> {
        let _guard = self.write_lock()?;
        let active_mesh = self.index.active_mesh_operation()?;
        let db = self.index.connection();
        db.execute_batch(&self.index.local_sql("DELETE FROM {workspace_commit};"))?;
        let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
        let dir = self.talos_dir.join("transition");
        fs::create_dir(&dir)?;
        let mut state = BTreeMap::new();
        for name in STATE {
            let path = self.talos_dir.join(name);
            let prior = if path.try_exists()? {
                Some(fs::read_to_string(path)?)
            } else {
                None
            };
            state.insert(name.to_string(), prior);
        }
        let mut work = Workspace {
            repo: self,
            dir,
            journal: Journal {
                changes: vec![],
                state,
            },
            planned_removals: HashSet::new(),
            decoder: PolyMeshDecoder::default(),
        };
        work.persist()?;
        let result = (|| {
            let output = run(&mut work)?;
            durability::sync_directory(&self.talos_dir)?;
            tx.execute(
                &self
                    .index
                    .local_sql("INSERT INTO {workspace_commit} VALUES(1)"),
                [],
            )?;
            checkpoint(Event::WorkspaceMarked, &self.talos_dir)?;
            tx.commit()?;
            Ok(output)
        })();
        if result.is_err() {
            self.recover_workspace()?;
            self.flush_pending_ref_audit()?;
            return result;
        }
        self.finish_transition(active_mesh)
            .map_err(durability::after_commit)?;
        result
    }

    fn finish_transition(&self, active_mesh: Option<crate::index::MeshOperationRow>) -> Result<()> {
        checkpoint(Event::WorkspaceCommitted, &self.talos_dir)?;
        self.recover_workspace()?;
        checkpoint(Event::WorkspaceRecovered, &self.talos_dir)?;
        if let Some(op) = active_mesh {
            if self.index.active_mesh_operation()?.is_none() {
                self.cleanup_mesh_side_dir(&op.operation_id);
            }
        }
        self.flush_pending_ref_audit()
    }
}

impl Workspace<'_> {
    pub(in crate::repo) fn planned_fingerprints(&self) -> BTreeMap<String, Option<Hash>> {
        self.journal
            .changes
            .iter()
            .map(|c| (c.path.clone(), c.after))
            .collect()
    }

    fn persist(&self) -> Result<()> {
        atomic_write(
            &self.dir.join("journal.json"),
            &serde_json::to_vec(&self.journal)?,
        )?;
        durability::sync_directory(&self.repo.talos_dir)
    }

    fn inspect_target(&self, rel: &str, path: &Path, has_target: bool) -> Result<Option<Hash>> {
        if let Some(prefix) = blocking_file_prefix(&self.repo.root, rel)? {
            if has_target && self.planned_removals.contains(&prefix) {
                return Ok(None);
            }
            return Err(TalosError::InvalidOperation(format!(
                "path collision at {rel}"
            )));
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() || meta.is_symlink() => {
                let mode = file_mode::mode(&meta)?;
                Ok(Some(file_mode::fingerprint(
                    file_mode::content_hash(path, mode)?,
                    mode,
                )))
            }
            Ok(meta) if meta.is_dir() && has_target => {
                for entry in walkdir::WalkDir::new(path) {
                    let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
                    if entry.file_type().is_file() || entry.file_type().is_symlink() {
                        let sub = self
                            .repo
                            .normalize_rel_path(&entry.path().to_string_lossy())?;
                        if !self.planned_removals.contains(&sub) {
                            return Err(TalosError::InvalidOperation(format!(
                                "path collision at {rel}"
                            )));
                        }
                    }
                }
                Ok(None)
            }
            Ok(_) => Err(TalosError::InvalidOperation(format!(
                "unsafe workspace path {}",
                path.display()
            ))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn stage_change(
        &mut self,
        rel: &str,
        after: Option<Hash>,
        tracked: bool,
        discard: bool,
        write_prepared: impl FnOnce(&Path, &mut PolyMeshDecoder) -> Result<()>,
    ) -> Result<()> {
        let repo = self.repo;
        let path = repo.checked_leaf(rel)?;
        let before = self.inspect_target(rel, &path, after.is_some())?;
        if before.is_some() && !tracked {
            return Err(TalosError::InvalidOperation(format!(
                "untracked file would be overwritten: {rel}"
            )));
        }
        if before == after {
            return Ok(());
        }
        if let Some(lock) = repo.index.get_lock(rel)? {
            if !repo.owns_lock(&lock.owner) {
                return Err(TalosError::PathLocked {
                    path: rel.into(),
                    owner: lock.owner,
                    branch: lock.branch,
                });
            }
        }
        if !discard && before.is_some() {
            let mode = file_mode::mode(&fs::symlink_metadata(&path)?)?;
            let expected = repo
                .index
                .get_working_stat(rel)?
                .filter(|w| w.hydrated)
                .map(|w| file_mode::fingerprint(w.content_hash, mode));
            if expected != before {
                return Err(TalosError::InvalidOperation(format!(
                    "local edits at {rel}"
                )));
            }
        }
        if after.is_some() {
            let next = self.dir.join(format!("new-{}", self.journal.changes.len()));
            write_prepared(&next, &mut self.decoder)?;
            if !fs::symlink_metadata(&next)?.is_symlink() {
                File::open(&next)?.sync_all()?;
            }
        } else if before.is_some() {
            self.planned_removals.insert(rel.into());
        }
        self.journal.changes.push(Change {
            path: rel.into(),
            before,
            after,
        });
        Ok(())
    }

    pub(in crate::repo) fn prepare(
        &mut self,
        rel: &str,
        target: Option<&TreeEntry>,
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        let repo = self.repo;
        let hash = target
            .map(|entry| {
                repo.get_artifact(&entry.artifact_id)
                    .map(|a| a.content_hash)
            })
            .transpose()?;
        let mode = target.map_or(file_mode::REGULAR, |entry| entry.mode.as_str());
        if !matches!(
            mode,
            file_mode::REGULAR | file_mode::EXECUTABLE | file_mode::LINK
        ) {
            return Err(TalosError::InvalidOperation(format!(
                "unsupported tree mode {mode} at {rel}"
            )));
        }
        let link = target
            .filter(|_| mode == file_mode::LINK)
            .map(|entry| repo.read_artifact_bytes(&entry.artifact_id))
            .transpose()?;
        if let Some(bytes) = &link {
            repo.validate_link(rel, bytes)?;
        }
        let after = hash.map(|hash| file_mode::fingerprint(hash, mode));
        self.stage_change(rel, after, tracked, discard, |next, decoder| {
            if let Some(bytes) = &link {
                return file_mode::create_link(next, bytes);
            }
            let layout = repo.load_layout(&hash.unwrap())?;
            decode_layout_to_file_with_cache(&layout, &repo.chunks, next, decoder)?;
            if mode == file_mode::EXECUTABLE {
                file_mode::set_executable(next)?;
            }
            Ok(())
        })
    }

    pub(in crate::repo) fn prepare_bytes(
        &mut self,
        rel: &str,
        bytes: &[u8],
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        self.prepare_mode_bytes(rel, bytes, file_mode::REGULAR, tracked, discard)
    }

    pub(in crate::repo) fn prepare_mode_bytes(
        &mut self,
        rel: &str,
        bytes: &[u8],
        mode: &str,
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        let after = Some(file_mode::fingerprint(Hash::of_bytes(bytes), mode));
        self.stage_change(rel, after, tracked, discard, |next, _| {
            fs::write(next, bytes)?;
            if mode == file_mode::EXECUTABLE {
                file_mode::set_executable(next)?;
            }
            Ok(())
        })
    }

    pub(in crate::repo) fn apply(&self) -> Result<()> {
        self.persist()?;
        let mut removed = BTreeSet::new();
        for phase in [false, true] {
            for (i, change) in self.journal.changes.iter().enumerate() {
                if change.after.is_some() != phase {
                    continue;
                }
                let path = self.repo.checked_leaf(&change.path)?;
                if read_if_file(&self.repo.root, &change.path, &path)? != change.before {
                    return Err(TalosError::InvalidOperation(format!(
                        "workspace changed at {}",
                        change.path
                    )));
                }
                if change.before.is_some() {
                    fs::rename(&path, self.dir.join(format!("old-{i}")))?;
                    durability::sync_directory(&self.dir)?;
                }
                if phase {
                    let parent = path.parent().unwrap();
                    durability::create_dir_all_durable(&self.repo.root, parent)?;
                    fs::hard_link(self.dir.join(format!("new-{i}")), &path)?;
                    durability::sync_parent_chain(&path, &self.repo.root)?;
                } else {
                    prune_empty_parents(&path, &self.repo.root);
                    removed.insert(path);
                }
            }
        }
        sync_surviving_directories(&self.repo.root, &removed)?;
        for change in self.journal.changes.iter().filter(|c| c.after.is_some()) {
            let path = self.repo.checked_leaf(&change.path)?;
            if fs::symlink_metadata(&path)?.is_symlink() {
                self.repo
                    .validate_link(&change.path, &file_mode::link_bytes(&path)?)?;
            }
        }
        Ok(())
    }
}
