use super::*;

impl TalosRepo {
    pub fn status(&self) -> Result<StatusReport> {
        let ignore = IgnoreMatcher::load(&self.root)?;
        let (branch, head_snapshot) = self.read_head()?;
        let staged = self.index.list_staging()?;
        let locks = self.index.list_locks()?;
        let conflicts = self.index.list_conflicts()?;

        let working_stats: HashMap<String, WorkingStatRow> = self
            .index
            .list_working_stats()?
            .into_iter()
            .map(|r| (r.path.clone(), r))
            .collect();
        let expected_map = self.overlay(head_snapshot, staged.iter().cloned())?;
        let workspace_files: BTreeSet<String> = self.walk_workspace(&ignore)?.into_iter().collect();

        let mut modified = Vec::new();
        let mut deleted = Vec::new();
        let mut untracked = Vec::new();
        let mut lazy_unhydrated = Vec::new();

        for (path, entry) in &expected_map {
            let exp_aid = &entry.artifact_id;
            let abs = self.checked_file(path)?;
            if !abs.try_exists()? {
                let is_lazy = working_stats
                    .get(path)
                    .map(|ws| !ws.hydrated && ws.artifact_id == *exp_aid)
                    .unwrap_or(false);
                if is_lazy {
                    lazy_unhydrated.push(path.clone());
                } else {
                    deleted.push(path.clone());
                }
                continue;
            }
            let meta = fs::metadata(&abs)?;
            let mtime = file_mtime_ns(&meta);
            let size = meta.len();

            if let Some(ws) = working_stats.get(path) {
                if matches_working_stat(ws, *exp_aid, &abs, &meta)? {
                    continue;
                }
            }
            let art: Artifact = self.objects.get(exp_aid)?;
            let cur_hash = hash_file(&abs)?;
            if cur_hash != art.content_hash {
                modified.push(path.clone());
            } else {
                self.index.upsert_working_stat(&WorkingStatRow {
                    path: path.clone(),
                    mtime_ns: mtime,
                    size_bytes: size,
                    artifact_id: *exp_aid,
                    content_hash: cur_hash,
                    hydrated: true,
                })?;
            }
        }

        for path in workspace_files {
            if !expected_map.contains_key(&path) {
                untracked.push(path);
            }
        }

        Ok(StatusReport {
            tracking: branch
                .as_deref()
                .map(|b| self.branch_tracking(b))
                .transpose()?
                .flatten(),
            branch,
            head_snapshot,
            offline: self.config.repo.offline,
            staged,
            modified,
            deleted,
            untracked,
            lazy_unhydrated,
            locks,
            conflicts,
        })
    }
}
