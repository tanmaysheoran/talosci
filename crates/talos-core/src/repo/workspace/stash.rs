use super::file_mode;
use super::*;
use rusqlite::params;

#[derive(Serialize)]
pub struct Stash {
    id: i64,
    base: Hash,
    staged: Hash,
    workspace: Hash,
    message: String,
    created_at: String,
}

impl TalosRepo {
    fn private_tree(&self, base: Hash, entries: Entries, message: &str) -> Result<Hash> {
        let snap = Snapshot {
            obj_type: "snapshot".into(),
            parents: vec![base],
            tree_id: self
                .objects
                .put(&Tree::new(entries.into_values().collect()))?,
            derivations: vec![],
            gate_summary: GateSummary::default(),
            author: self.effective_author(),
            actor_type: ActorType::Human,
            timestamp: Utc::now().to_rfc3339(),
            message: message.into(),
            tags: vec![],
        };
        let id = self.objects.put(&snap)?;
        self.confirm_snapshot(&id, Scope::Local)?;
        self.index.insert_snapshot(&id, &snap)?;
        Ok(id)
    }

    pub(in crate::repo) fn save_changes(
        &self,
        message: &str,
        untracked: bool,
        recovery_only: bool,
    ) -> Result<Option<Entries>> {
        let st = self.status()?;
        if st.staged.is_empty()
            && st.modified.is_empty()
            && st.deleted.is_empty()
            && (!untracked || st.untracked.is_empty())
        {
            return Ok(None);
        }
        let base = self.resolve_rev("HEAD")?;
        let mut files = self.staged_entries()?;
        let staged = self.private_tree(base, files.clone(), message)?;
        for path in st.deleted {
            files.remove(&path);
        }
        let extra = st.untracked.into_iter().filter(|_| untracked);
        for path in st.modified.into_iter().chain(extra) {
            let mode = file_mode::mode(&fs::symlink_metadata(self.checked_leaf(&path)?)?)?;
            let report = self.ingest_locked_file(&path)?;
            files.insert(
                path.clone(),
                TreeEntry {
                    path,
                    artifact_id: report.artifact_id,
                    mode: mode.into(),
                    hydration: report.hydration,
                },
            );
        }
        let workspace = self.private_tree(base, files.clone(), message)?;
        let now = Utc::now().to_rfc3339();
        let dropped = recovery_only.then_some(now.as_str());
        self.index.connection().execute(
            "INSERT INTO stashes(base,staged,workspace,message,created_at,dropped_at) VALUES(?,?,?,?,?,?)",
            params![
                base.to_hex(),
                staged.to_hex(),
                workspace.to_hex(),
                message,
                now,
                dropped
            ],
        )?;
        if recovery_only {
            self.index.record_recovery(
                "refs/recovery/reset",
                Some(base),
                workspace,
                &self.effective_author(),
                "reset_backup",
                message,
            )?;
        }
        Ok(Some(files))
    }

    pub fn stash_list(&self) -> Result<Vec<Stash>> {
        let mut stmt = self.index.connection().prepare(
            "SELECT id,base,staged,workspace,message,created_at
             FROM stashes WHERE dropped_at IS NULL ORDER BY id DESC",
        )?;
        let mut rows = stmt.query([])?;
        let mut list = vec![];
        while let Some(row) = rows.next()? {
            list.push(Stash {
                id: row.get(0)?,
                base: Hash::from_hex(&row.get::<_, String>(1)?)?,
                staged: Hash::from_hex(&row.get::<_, String>(2)?)?,
                workspace: Hash::from_hex(&row.get::<_, String>(3)?)?,
                message: row.get(4)?,
                created_at: row.get(5)?,
            });
        }
        Ok(list)
    }

    pub fn stash_push(&self, message: &str, untracked: bool) -> Result<()> {
        self.transition(|work| {
            self.require_idle()?;
            let Some(saved) = self.save_changes(message, untracked, false)? else {
                return Err(TalosError::InvalidOperation("no local changes".into()));
            };
            let head = self.entries(self.read_head()?.1)?;
            let mut removed = Vec::new();
            for (path, entry) in &saved {
                if !head.contains_key(path) {
                    let abs = self.checked_leaf(path)?;
                    if file_mode::present(&abs)?
                        && (file_mode::mode(&fs::symlink_metadata(&abs)?)? != entry.mode
                            || file_mode::content_hash(&abs, &entry.mode)?
                                != self.get_artifact(&entry.artifact_id)?.content_hash)
                    {
                        return Err(TalosError::InvalidOperation(format!(
                            "concurrent edit at {path}"
                        )));
                    }
                    work.prepare(path, None, true, true)?;
                    removed.push(path.clone());
                }
            }
            for (path, entry) in &head {
                let before = saved.get(path);
                if before == Some(entry) {
                    continue;
                }
                let abs = self.checked_leaf(path)?;
                let matches_head = file_mode::present(&abs)?
                    && file_mode::mode(&fs::symlink_metadata(&abs)?)? == entry.mode
                    && file_mode::content_hash(&abs, &entry.mode)?
                        == self.get_artifact(&entry.artifact_id)?.content_hash;
                work.prepare(path, Some(entry), before.is_some() || matches_head, true)?;
            }
            work.apply()?;
            self.index.clear_staging()?;
            for path in removed {
                self.index.delete_working_stat(&path)?;
            }
            for (path, entry) in head {
                if file_mode::present(&self.checked_leaf(&path)?)? {
                    self.refresh_stat(&entry, true)?;
                }
            }
            Ok(())
        })
    }

    fn stash_at(&self, n: usize) -> Result<Stash> {
        self.stash_list()?
            .into_iter()
            .nth(n)
            .ok_or_else(|| TalosError::InvalidOperation(format!("no stash@{{{n}}}")))
    }

    pub fn stash_show(&self, n: usize) -> Result<serde_json::Value> {
        let item = self.stash_at(n)?;
        self.compare(
            Some(&item.base.to_hex()),
            Some(&item.workspace.to_hex()),
            false,
            &[],
            false,
        )
    }

    pub fn stash_drop(&self, n: Option<usize>) -> Result<()> {
        self.transition(|_| self.drop_saved(n.map(|n| self.stash_at(n).map(|s| s.id)).transpose()?))
    }

    fn drop_saved(&self, id: Option<i64>) -> Result<()> {
        self.index.connection().execute(
            "UPDATE stashes SET dropped_at=?1 WHERE dropped_at IS NULL AND (?2 IS NULL OR id=?2)",
            params![Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    fn merge_stash_tree(
        &self,
        base_snap: Hash,
        head_snap: Option<Hash>,
        side_snap: Hash,
        base: &Entries,
        head: &Entries,
        side: &Entries,
    ) -> Result<Entries> {
        let discovery = self.discover_mesh_groups(base, head, side)?;
        let mut merged = head.clone();
        for path in base
            .keys()
            .chain(side.keys())
            .filter(|p| !discovery.consumed_paths.contains(*p))
            .collect::<BTreeSet<_>>()
        {
            if base.get(path) == side.get(path) || head.get(path) == side.get(path) {
                continue;
            }
            let target = if head.get(path) != base.get(path) {
                match self.combine_entries(path, base.get(path), head.get(path), side.get(path))? {
                    merge::CombineOutcome::Merged(m) => Some(m),
                    merge::CombineOutcome::Conflict(_, _) => {
                        return Err(TalosError::MergeConflict(path.clone()));
                    }
                }
            } else {
                side.get(path).cloned()
            };
            match target {
                Some(entry) => {
                    merged.insert(path.clone(), entry);
                }
                None => {
                    merged.remove(path);
                }
            }
        }

        let empty_choices = BTreeMap::new();
        for group in &discovery.groups {
            let comp_id =
                crate::cas::serialize_canonical(&(base_snap, side_snap, &group.dir_path))?.0;
            let planned = self.plan_mesh_group(
                group,
                Some(base_snap),
                head_snap,
                Some(side_snap),
                &merged,
                &empty_choices,
                &comp_id,
            )?;
            if planned.decision.outcome != crate::repo::MeshOutcome::AutoMerged {
                return Err(TalosError::MergeConflict(format!(
                    "stash mesh group '{}' requires review or resolution ({})",
                    group.dir_path,
                    planned.decision.outcome.as_str()
                )));
            }
            for out in planned.outputs {
                if out.deleted {
                    merged.remove(&out.path);
                } else if let Some(aid) = out.artifact_id {
                    merged.insert(
                        out.path.clone(),
                        TreeEntry {
                            path: out.path,
                            artifact_id: aid,
                            mode: out.mode.unwrap_or_else(|| "0644".into()),
                            hydration: out.hydration.unwrap_or(Hydration::Eager),
                        },
                    );
                }
            }
        }
        Ok(merged)
    }

    pub fn stash_apply(&self, n: usize, pop: bool, index: bool) -> Result<()> {
        self.transition(|work| {
            self.require_idle()?;
            self.require_clean()?;
            let item = self.stash_at(n)?;
            for saved in [&item.staged, &item.workspace] {
                self.confirm_snapshot(saved, Scope::Local)?;
            }
            let head_snap = self.read_head()?.1;
            let head = self.entries(head_snap)?;
            let base = self.entries(Some(item.base))?;
            let staged = self.entries(Some(item.staged))?;
            let saved = self.entries(Some(item.workspace))?;

            let target_worktree =
                self.merge_stash_tree(item.base, head_snap, item.workspace, &base, &head, &saved)?;
            let target_index = if index {
                Some(self.merge_stash_tree(
                    item.base,
                    head_snap,
                    item.staged,
                    &base,
                    &head,
                    &staged,
                )?)
            } else {
                None
            };

            for path in head
                .keys()
                .chain(target_worktree.keys())
                .collect::<BTreeSet<_>>()
            {
                if head.get(path) == target_worktree.get(path) {
                    continue;
                }
                work.prepare(
                    path,
                    target_worktree.get(path),
                    head.contains_key(path),
                    false,
                )?;
                self.index.delete_working_stat(path)?;
            }
            work.apply()?;
            if let Some(next_index) = target_index {
                self.stage_difference(&head, &next_index)?;
            }
            if pop {
                self.drop_saved(Some(item.id))?;
            }
            Ok(())
        })
    }
}
