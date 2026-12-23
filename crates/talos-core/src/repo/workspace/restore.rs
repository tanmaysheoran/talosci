use super::file_mode;
use super::*;

impl TalosRepo {
    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        self.transition(|_| {
            let targets = if paths.is_empty() {
                self.index
                    .list_staging()?
                    .into_iter()
                    .map(|row| row.path)
                    .collect()
            } else {
                paths
                    .iter()
                    .map(|p| self.normalize_rel_path(p))
                    .collect::<Result<BTreeSet<_>>>()?
            };
            self.guard_mesh_paths_on_stage(&targets)?;
            for path in &targets {
                self.index.delete_staging(path)?;
            }
            self.invalidate_mesh_inputs(&targets)
        })
    }

    pub fn restore(&self, paths: &[String], source: Option<&str>, staged: bool) -> Result<()> {
        self.transition(|work| {
            let head = self.entries(self.read_head()?.1)?;
            let current = self.staged_entries()?;
            let from = match source {
                Some(rev) => {
                    let id = self.resolve_rev(rev)?;
                    self.confirm_snapshot(&id, Scope::Local)?;
                    self.entries(Some(id))?
                }
                None if staged => head.clone(),
                None => current.clone(),
            };
            let paths = paths
                .iter()
                .map(|p| self.normalize_rel_path(p))
                .collect::<Result<BTreeSet<_>>>()?;
            self.guard_mesh_paths_on_stage(&paths)?;
            for path in &paths {
                let target = from.get(path);
                if target.is_none() && !current.contains_key(path) && !head.contains_key(path) {
                    return Err(TalosError::InvalidOperation(format!(
                        "untracked path {path}"
                    )));
                }
                if staged {
                    if target == head.get(path) {
                        self.index.delete_staging(path)?;
                    } else {
                        self.stage_entry(path, target)?;
                    }
                } else {
                    work.prepare(
                        path,
                        target,
                        current.contains_key(path) || head.contains_key(path),
                        true,
                    )?;
                }
            }
            if staged {
                self.invalidate_mesh_inputs(&paths)?;
            } else {
                work.apply()?;
                for path in &paths {
                    self.index.delete_working_stat(path)?;
                    if let Some(entry) = from.get(path) {
                        self.refresh_stat(entry, true)?;
                    }
                }
            }
            Ok(())
        })
    }

    pub(in crate::repo) fn stage_difference(&self, base: &Entries, next: &Entries) -> Result<()> {
        self.index.clear_staging()?;
        for path in base.keys().chain(next.keys()).collect::<BTreeSet<_>>() {
            if base.get(path) != next.get(path) {
                self.stage_entry_op(path, next.get(path), base.contains_key(path))?;
            }
        }
        Ok(())
    }

    pub fn reset(&self, rev: &str, mode: &str) -> Result<Hash> {
        self.transition(|work| {
            self.require_idle()?;
            let id = self.resolve_rev(rev)?;
            let target = self.entries(Some(id))?;
            match mode {
                "soft" => self.stage_difference(&target, &self.staged_entries()?)?,
                "mixed" => self.index.clear_staging()?,
                "hard" => {
                    self.save_changes("Before hard reset", false, true)?;
                    self.replace_tree(work, &target, false, true)?;
                }
                _ => {
                    return Err(TalosError::InvalidOperation(
                        "choose soft, mixed or hard".into(),
                    ))
                }
            }
            self.publish_head(self.read_head()?.0.as_deref(), id, "reset")
        })
    }

    pub fn remove_file(&self, path: &str, cached: bool) -> Result<()> {
        self.change_path(path, None, cached)
    }

    pub fn move_file(&self, path: &str, dest: &str) -> Result<()> {
        self.change_path(path, Some(dest), false)
    }

    fn change_path(&self, path: &str, destination: Option<&str>, cached: bool) -> Result<()> {
        self.transition(|work| {
            self.require_idle()?;
            let path = self.normalize_rel_path(path)?;
            let current = self.staged_entries()?;
            let entry = current
                .get(&path)
                .ok_or_else(|| TalosError::InvalidOperation(format!("untracked path {path}")))?;
            let head = self.entries(self.read_head()?.1)?;
            let dest = destination
                .map(|s| self.normalize_rel_path(s))
                .transpose()?;
            if let Some(name) = &dest {
                if current.contains_key(name) {
                    return Err(TalosError::InvalidOperation(
                        "destination already tracked".into(),
                    ));
                }
                work.prepare(name, Some(entry), false, false)?;
            }
            let changed = head.get(&path) != Some(entry);
            let abs = self.checked_leaf(&path)?;
            let present = file_mode::present(&abs)?;
            let matches = present
                && file_mode::mode(&fs::symlink_metadata(&abs)?)? == entry.mode
                && file_mode::content_hash(&abs, &entry.mode)?
                    == self.get_artifact(&entry.artifact_id)?.content_hash;
            if (changed && dest.is_none() && (!cached || !matches))
                || (!cached && present && !matches)
            {
                return Err(TalosError::InvalidOperation(
                    "file has staged or local changes".into(),
                ));
            }
            if !cached {
                work.prepare(&path, None, true, true)?;
                work.apply()?;
            }
            self.index.delete_working_stat(&path)?;
            if head.contains_key(&path) {
                self.stage_entry(&path, None)?;
            } else {
                self.index.delete_staging(&path)?;
            }
            if let Some(path) = dest {
                let moved = TreeEntry {
                    path,
                    ..entry.clone()
                };
                self.stage_entry(&moved.path, Some(&moved))?;
                self.refresh_stat(&moved, true)?;
            }
            Ok(())
        })
    }
}
