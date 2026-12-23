use super::*;
use crate::index::GcPinKind;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

#[derive(Default)]
struct Reachability {
    snapshots: HashSet<Hash>,
    objects: HashSet<Hash>,
    contents: HashSet<Hash>,
    derivations: HashSet<Hash>,
    chunks: HashSet<Hash>,
}

impl TalosRepo {
    /// Collect unused storage outside the configured recovery window.
    pub fn gc(&self, dry_run: bool) -> Result<GcReport> {
        self.gc_with_roots(dry_run, &[])
    }

    /// Preserve caller-provided snapshots, including active runs and pull requests.
    pub fn gc_with_roots(&self, dry_run: bool, extra_roots: &[Hash]) -> Result<GcReport> {
        self.gc_with_options(dry_run, false, false, extra_roots)
    }

    /// An immediate sweep requires confirmation and preserves all live dependencies.
    pub fn gc_with_options(
        &self,
        dry_run: bool,
        prune_now: bool,
        confirmed: bool,
        extra_roots: &[Hash],
    ) -> Result<GcReport> {
        if prune_now && !dry_run && !confirmed {
            return Err(TalosError::InvalidOperation(
                "immediate pruning requires explicit confirmation".into(),
            ));
        }
        let _guard = self.write_lock()?;
        if self
            .promises()?
            .parents
            .values()
            .flatten()
            .any(|id| !self.objects.exists(id))
        {
            return Err(TalosError::InvalidOperation(
                "complete shallow history before collecting storage (fetch --unshallow)".into(),
            ));
        }
        self.ensure_private_cas()?;
        let tx =
            Transaction::new_unchecked(self.index.connection(), TransactionBehavior::Immediate)?;
        let config = RepoConfig::load(&self.common_dir.join(CONFIG_FILE))?;
        let cutoff = if prune_now || config.gc.retention_days == 0 {
            None
        } else {
            Some(Utc::now().timestamp_millis() - i64::from(config.gc.retention_days) * 86_400_000)
        };
        let (stash_roots, expired_stashes) = self.index.stash_gc_roots(cutoff)?;
        let live = self.gc_reachability(cutoff, extra_roots.iter().copied().chain(stash_roots))?;
        let chunks: Vec<_> = self
            .chunks
            .list_all()?
            .into_iter()
            .filter(|hash| !live.chunks.contains(hash))
            .collect();
        let objects: Vec<_> = self
            .objects
            .list_all()?
            .into_iter()
            .filter(|hash| !live.objects.contains(hash))
            .collect();
        let layouts: Vec<_> = self
            .index
            .list_layouts()?
            .into_iter()
            .filter(|row| !live.contents.contains(&row.content_hash))
            .collect();
        let snapshots: Vec<_> = self
            .index
            .list_snapshot_ids()?
            .into_iter()
            .filter(|hash| !live.snapshots.contains(hash))
            .collect();
        let derivations: Vec<_> = self
            .index
            .list_derivation_ids()?
            .into_iter()
            .filter(|hash| !live.derivations.contains(hash))
            .collect();
        let mut bytes_reclaimed = 0;
        for chunk in &chunks {
            bytes_reclaimed += self.chunks.disk_size(chunk)?;
        }
        for object in &objects {
            bytes_reclaimed += fs::metadata(self.objects.object_path(object))?.len();
        }
        if !dry_run {
            for id in expired_stashes {
                self.index.remove_expired_stash(id)?;
            }
            for snapshot in &snapshots {
                self.index.delete_snapshot_row(snapshot)?;
                self.index.remove_snapshot_retention(snapshot)?;
            }
            for object in &objects {
                self.index.remove_snapshot_retention(object)?;
            }
            for layout in &layouts {
                self.index.delete_layout(&layout.content_hash)?;
            }
            for derivation in &derivations {
                self.index.delete_derivation_row(derivation)?;
            }
        }
        tx.commit()?;
        if !dry_run {
            let tx = Transaction::new_unchecked(
                self.index.connection(),
                TransactionBehavior::Immediate,
            )?;
            for chunk in &chunks {
                self.chunks.delete(chunk)?;
            }
            for object in &objects {
                self.objects.delete(object)?;
            }
            tx.commit()?;
        }
        Ok(GcReport {
            dry_run,
            live_snapshots: live.snapshots.len(),
            live_objects: live.objects.len(),
            live_chunks: live.chunks.len(),
            chunks_removed: chunks.len(),
            objects_removed: objects.len(),
            layouts_removed: layouts.len(),
            snapshots_removed: snapshots.len(),
            derivations_removed: derivations.len(),
            bytes_reclaimed,
        })
    }

    fn gc_reachability(
        &self,
        cutoff: Option<i64>,
        additional: impl IntoIterator<Item = Hash>,
    ) -> Result<Reachability> {
        let mut live = Reachability::default();
        let mut snapshots: Vec<_> = additional.into_iter().collect();
        snapshots.extend(self.hosted_gc_roots()?);
        snapshots.extend(
            self.index
                .list_refs(None)?
                .into_iter()
                .map(|row| row.target_snapshot_id),
        );
        if let Some(cutoff) = cutoff {
            snapshots.extend(self.index.retained_snapshots(cutoff)?);
        }
        let mut artifacts = HashSet::new();
        for (id, root) in self.registered_worktrees()? {
            let control = root.join(TALOS_DIR);
            if control.join("transition").try_exists()? || control.join("SEQUENCER").try_exists()? {
                return Err(TalosError::InvalidOperation(format!(
                    "recover or finish the pending workspace operation at {}",
                    root.display()
                )));
            }
            snapshots.extend(self.read_head_at(&control)?.1);
            let mut view = SqliteIndex::open_read_only(&self.common_dir.join(INDEX_FILE))?;
            view.use_worktree(id);
            self.gc_workspace_roots(&control, &view, &mut snapshots, &mut artifacts)?;
        }
        let mut derivations = Vec::new();
        for (kind, hash) in self.index.all_mesh_roots()? {
            match kind.as_str() {
                "snapshot" => snapshots.push(hash),
                "artifact" => {
                    artifacts.insert(hash);
                }
                "derivation" => derivations.push(hash),
                "chunk" => {
                    live.chunks.insert(hash);
                }
                other => {
                    return Err(TalosError::InvalidOperation(format!(
                        "corrupt mesh root kind '{other}'"
                    )));
                }
            }
        }
        for (kind, hash) in self.index.gc_pins()? {
            match kind {
                GcPinKind::Snapshot => snapshots.push(hash),
                GcPinKind::Artifact => { artifacts.insert(hash); }
                GcPinKind::Derivation => derivations.push(hash),
                GcPinKind::Chunk => { live.chunks.insert(hash); }
                GcPinKind::Workspace => return Err(TalosError::InvalidOperation(
                    "a scratch workspace is using shared storage; finish the operation before collecting storage".into(),
                )),
            }
        }
        self.gc_expand(live, snapshots, artifacts, derivations)
    }

    fn gc_workspace_roots(
        &self,
        control: &Path,
        index: &SqliteIndex,
        snapshots: &mut Vec<Hash>,
        artifacts: &mut HashSet<Hash>,
    ) -> Result<()> {
        match fs::read_to_string(control.join(MERGE_HEAD_FILE)) {
            Ok(raw) => snapshots.push(Hash::from_hex(raw.trim())?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
        match fs::read(control.join("MERGE_STATE")) {
            Ok(raw) => {
                let state: serde_json::Value = serde_json::from_slice(&raw)?;
                for key in ["head", "incoming"] {
                    let hex = state[key].as_str().ok_or_else(|| {
                        TalosError::InvalidOperation("corrupt merge state".into())
                    })?;
                    snapshots.push(Hash::from_hex(hex)?);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
        artifacts.extend(
            index
                .list_staging()?
                .into_iter()
                .filter_map(|row| row.artifact_id),
        );
        for conflict in index.list_conflicts()? {
            artifacts.extend(
                [
                    conflict.base_artifact_id,
                    conflict.ours_artifact_id,
                    conflict.theirs_artifact_id,
                ]
                .into_iter()
                .flatten(),
            );
        }
        Ok(())
    }

    fn gc_expand(
        &self,
        mut live: Reachability,
        mut snapshots: Vec<Hash>,
        mut artifacts: HashSet<Hash>,
        mut derivations: Vec<Hash>,
    ) -> Result<Reachability> {
        while let Some(id) = snapshots.pop() {
            if !live.snapshots.insert(id) {
                continue;
            }
            let snapshot: Snapshot = self.objects.get(&id)?;
            live.objects.insert(id);
            snapshots.extend(snapshot.parents);
            derivations.extend(snapshot.derivations);
            if live.objects.insert(snapshot.tree_id) {
                let tree: Tree = self.objects.get(&snapshot.tree_id)?;
                artifacts.extend(tree.entries.into_iter().map(|entry| entry.artifact_id));
            }
        }
        for id in derivations {
            if live.derivations.insert(id) {
                let derivation: Derivation = self.objects.get(&id)?;
                live.objects.insert(id);
                artifacts.extend(
                    derivation
                        .inputs
                        .values()
                        .chain(derivation.outputs.values())
                        .copied(),
                );
            }
        }
        for id in artifacts {
            let artifact: Artifact = self.objects.get(&id)?;
            live.objects.insert(id);
            if live.contents.insert(artifact.content_hash) {
                let row = self
                    .index
                    .get_layout(&artifact.content_hash)?
                    .ok_or_else(|| TalosError::LayoutNotFound(artifact.content_hash.to_hex()))?;
                let layout: Layout = self.objects.get(&row.layout_id)?;
                layout.validate()?;
                if layout.content_hash != artifact.content_hash
                    || layout.size_bytes != artifact.size_bytes
                {
                    return Err(TalosError::InvalidOperation(format!(
                        "layout does not match artifact {id}"
                    )));
                }
                live.objects.insert(row.layout_id);
                live.chunks.extend(layout.referenced_chunks());
            }
        }
        Ok(live)
    }

    fn hosted_gc_roots(&self) -> Result<Vec<Hash>> {
        let workbench = self.common_dir.join("workbench");
        let mut roots = Vec::new();
        for (database, query) in [
            ("collab.sqlite", "SELECT head_snapshot FROM pull_requests WHERE state = 'open' UNION SELECT base_snapshot FROM pull_requests WHERE state = 'open'"),
            ("runs.sqlite", "SELECT rev FROM runs WHERE state IN ('queued', 'running')"),
        ] {
            let path = workbench.join(database);
            if !path.try_exists()? {
                continue;
            }
            let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let mut statement = conn.prepare(query)?;
            let rows = statement.query_map([], |row| row.get::<_, Option<String>>(0))?;
            for row in rows {
                if let Some(snapshot) = row? {
                    roots.push(Hash::from_hex(&snapshot)?);
                }
            }
        }
        match fs::read_dir(self.common_dir.join("workbench-merges")) {
            Ok(mut entries) => {
                if entries.next().transpose()?.is_some() {
                    return Err(TalosError::InvalidOperation(
                        "finish pending hosted merges before collecting storage".into(),
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            Err(err) => return Err(err.into()),
        }
        Ok(roots)
    }

    fn ensure_private_cas(&self) -> Result<()> {
        let store = self.common_dir.canonicalize()?.join("store");
        if self.chunks.root().canonicalize()? != store.join("chunks")
            || self.objects.root().canonicalize()? != store.join("objects")
        {
            return Err(TalosError::InvalidOperation(
                "garbage collection requires a repository with its own object store".into(),
            ));
        }
        Ok(())
    }
}
