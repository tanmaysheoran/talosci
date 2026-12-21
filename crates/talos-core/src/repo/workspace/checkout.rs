use super::*;

impl TalosRepo {
    pub(in crate::repo) fn require_idle(&self) -> Result<()> {
        for name in [MERGE_HEAD_FILE, "MERGE_STATE", "SEQUENCER"] {
            if self.talos_dir.join(name).try_exists()? {
                return Err(TalosError::InvalidOperation(format!(
                    "{name} is pending; continue or abort the operation first"
                )));
            }
        }
        Ok(())
    }

    pub(in crate::repo) fn require_clean(&self) -> Result<StatusReport> {
        let st = self.status()?;
        if !st.conflicts.is_empty()
            || !st.staged.is_empty()
            || !st.modified.is_empty()
            || !st.deleted.is_empty()
        {
            return Err(TalosError::InvalidOperation(
                "working tree has uncommitted changes; commit or stash before proceeding".into(),
            ));
        }
        Ok(st)
    }

    pub(in crate::repo) fn replace_tree(
        &self,
        work: &mut Workspace,
        target: &Entries,
        lazy: bool,
        force: bool,
    ) -> Result<()> {
        let head = self.entries(self.read_head()?.1)?;
        let current = self.staged_entries()?;
        for path in current.keys().filter(|p| !target.contains_key(*p)) {
            work.prepare(path, None, true, force)?;
        }
        for (path, e) in target {
            let materialize = !lazy || e.hydration != Hydration::Lazy;
            work.prepare(
                path,
                materialize.then_some(e.artifact_id),
                current.contains_key(path) || head.contains_key(path),
                force,
            )?;
        }
        work.apply()?;
        self.index.clear_working_stat()?;
        self.index.clear_staging()?;
        self.index.clear_conflicts()?;
        for e in target.values() {
            self.refresh_stat(e, !lazy || e.hydration != Hydration::Lazy)?;
        }
        Ok(())
    }

    pub(in crate::repo) fn publish_head(
        &self,
        branch: Option<&str>,
        target: Hash,
        operation: &str,
    ) -> Result<Hash> {
        let old = self.read_head()?.1;
        let actor = self.effective_author();
        let reason = match branch {
            Some(name) => format!("refs/heads/{name}"),
            None => "detached".into(),
        };
        let text = match branch {
            Some(name) => {
                let reference = format!("refs/heads/{name}");
                if self.index.get_ref(&reference)? != Some(target) {
                    self.index
                        .set_ref_logged(&reference, &target, &actor, operation, &reason)?;
                }
                format!("ref: {reference}\n")
            }
            None => format!("{target}\n"),
        };
        atomic_write(&self.talos_dir.join(HEAD_FILE), text.as_bytes())?;
        self.index
            .record_head(old, Some(target), &actor, operation, &reason)?;
        Ok(target)
    }

    pub fn checkout(&self, target_ref: &str, lazy: bool, force: bool) -> Result<Hash> {
        self.transition(|work| {
            self.require_idle()?;
            if !force {
                self.require_clean()?;
            }
            let id = self.resolve_rev(target_ref)?;
            let name = target_ref.strip_prefix("refs/heads/").unwrap_or(target_ref);
            let branch = self
                .index
                .get_ref(&format!("refs/heads/{name}"))?
                .filter(|h| *h == id)
                .map(|_| name);
            self.replace_tree(work, &self.entries(Some(id))?, lazy, force)?;
            self.publish_head(branch, id, "checkout")
        })
    }

    pub fn integrate_fast_forward(&self, branch: &str, target: Hash, lazy: bool) -> Result<Hash> {
        self.integrate_fast_forward_with_force(branch, target, lazy, false)
    }

    pub fn integrate_fast_forward_with_force(
        &self,
        branch: &str,
        target: Hash,
        lazy: bool,
        force: bool,
    ) -> Result<Hash> {
        self.transition(|work| {
            self.require_idle()?;
            if !force {
                self.require_clean()?;
            }
            let branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
            if let Some(old) = self.index.get_ref(&format!("refs/heads/{branch}"))? {
                if !self.is_ancestor(&old, &target)? {
                    return Err(TalosError::InvalidOperation(
                        "non-fast-forward pull; merge the fetched branch".into(),
                    ));
                }
            }
            if self.read_head()?.0.as_deref() != Some(branch) {
                self.index.set_ref_logged(
                    &format!("refs/heads/{branch}"),
                    &target,
                    &self.effective_author(),
                    "pull",
                    "",
                )?;
                return Ok(target);
            }
            self.replace_tree(work, &self.entries(Some(target))?, lazy, force)?;
            self.publish_head(Some(branch), target, "pull")
        })
    }
}
