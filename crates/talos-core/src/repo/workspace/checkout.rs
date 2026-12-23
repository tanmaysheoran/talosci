use super::*;
use crate::cas::durability::{checkpoint, Event};

impl TalosRepo {
    pub(in crate::repo) fn require_idle(&self) -> Result<()> {
        for name in [MERGE_HEAD_FILE, "MERGE_STATE", "SEQUENCER"] {
            if self.talos_dir.join(name).try_exists()? {
                return Err(TalosError::InvalidOperation(format!(
                    "{name} is pending; continue or abort the operation first"
                )));
            }
        }
        if let Some(op) = self.index.active_mesh_operation()? {
            return Err(TalosError::InvalidOperation(format!(
                "mesh {} operation ({}) is pending in phase '{}'; review, continue, or abort first",
                op.kind, op.operation_id, op.phase
            )));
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
        let sparse = self.sparse_rules()?;
        self.replace_tree_selected(work, target, force, |entry| {
            sparse.includes(&entry.path) && (!lazy || entry.hydration != Hydration::Lazy)
        })
    }

    pub(in crate::repo) fn replace_tree_selected(
        &self,
        work: &mut Workspace,
        target: &Entries,
        force: bool,
        wanted: impl Fn(&TreeEntry) -> bool,
    ) -> Result<()> {
        let head = self.entries(self.read_head()?.1)?;
        let current = self.staged_entries()?;
        let promises = self.promises()?;
        let mut deferred = BTreeSet::new();
        for path in current.keys().filter(|p| !target.contains_key(*p)) {
            work.prepare(path, None, true, force)?;
        }
        for (path, e) in target {
            let materialize = wanted(e) && !self.is_filtered(e, &promises)?;
            if !materialize {
                deferred.insert(path);
            }
            if !materialize && !current.contains_key(path) && !head.contains_key(path) {
                continue;
            }
            work.prepare(
                path,
                materialize.then_some(e),
                current.contains_key(path) || head.contains_key(path),
                force,
            )?;
        }
        work.apply()?;
        self.index.clear_working_stat()?;
        self.index.clear_staging()?;
        self.index.clear_conflicts()?;
        for e in target.values() {
            if e.mode == workspace::file_mode::LINK && !deferred.contains(&e.path) {
                self.validate_link(
                    &e.path,
                    &workspace::file_mode::link_bytes(&self.checked_leaf(&e.path)?)?,
                )?;
            }
            self.refresh_stat(e, !deferred.contains(&e.path))?;
        }
        Ok(())
    }

    pub(in crate::repo) fn publish_head(
        &self,
        branch: Option<&str>,
        target: Hash,
        operation: &str,
    ) -> Result<Hash> {
        self.confirm_snapshot(&target, Scope::Local)?;
        self.publish_confirmed_head(branch, target, operation)
    }

    pub(in crate::repo) fn publish_confirmed_head(
        &self,
        branch: Option<&str>,
        target: Hash,
        operation: &str,
    ) -> Result<Hash> {
        if let Some(branch) = branch {
            self.ensure_branch_available(branch)?;
        }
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
        checkpoint(Event::HeadWritten, &self.talos_dir.join(HEAD_FILE))?;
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
            if let Some(branch) = branch {
                self.ensure_branch_available(branch)?;
            }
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
            self.ensure_branch_available(branch)?;
            if let Some(old) = self.index.get_ref(&format!("refs/heads/{branch}"))? {
                if !self.is_ancestor(&old, &target)? {
                    return Err(TalosError::InvalidOperation(
                        "non-fast-forward pull; merge the fetched branch".into(),
                    ));
                }
            }
            if self.read_head()?.0.as_deref() != Some(branch) {
                self.confirm_snapshot(&target, Scope::Local)?;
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
