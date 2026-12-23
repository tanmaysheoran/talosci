use super::*;
use crate::index::BranchUpstream;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchTracking {
    pub upstream: BranchUpstream,
    pub ahead: usize,
    pub behind: usize,
    pub diverged: bool,
    pub upstream_missing: bool,
}

impl TalosRepo {
    pub fn branch_list(&self) -> Result<Vec<BranchInfo>> {
        self.list_branches("refs/heads/")
    }

    pub fn remote_branch_list(&self) -> Result<Vec<BranchInfo>> {
        self.list_branches("refs/remotes/")
    }

    fn list_branches(&self, prefix: &str) -> Result<Vec<BranchInfo>> {
        let current = self.current_head_ref_name()?;
        let refs = self.index.list_refs(Some(prefix))?;
        Ok(refs
            .into_iter()
            .filter_map(|row| {
                let name = row.name.strip_prefix(prefix)?.to_string();
                Some(BranchInfo {
                    name,
                    target: row.target_snapshot_id,
                    is_current: current.as_deref() == Some(row.name.as_str()),
                })
            })
            .collect())
    }

    pub fn branch_create(&self, name: &str, start_rev: Option<&str>) -> Result<Hash> {
        validate_ref_name(name)?;
        let _guard = self.write_lock()?;
        let target = self.resolve_rev(start_rev.unwrap_or("HEAD"))?;
        self.confirm_snapshot(&target, Scope::Local)?;
        if !self.index.compare_and_swap_ref_logged(
            &format!("refs/heads/{name}"),
            None,
            &target,
            &self.effective_author(),
            "branch_create",
            start_rev.unwrap_or("HEAD"),
        )? {
            return Err(TalosError::RefAlreadyExists(name.to_string()));
        }
        self.flush_pending_ref_audit()?;
        Ok(target)
    }

    pub fn branch_delete(&self, name: &str) -> Result<()> {
        self.branch_delete_with_force(name, false)
    }

    pub fn branch_delete_with_force(&self, name: &str, force: bool) -> Result<()> {
        let _guard = self.write_lock()?;
        self.require_idle()?;
        self.ensure_branch_available(name)?;
        let (current, head) = self.read_head()?;
        if current.as_deref() == Some(name) {
            return Err(TalosError::InvalidOperation(format!(
                "cannot delete currently checked out branch '{name}'"
            )));
        }
        let reference = format!("refs/heads/{name}");
        let target = self
            .index
            .get_ref(&reference)?
            .ok_or_else(|| TalosError::RefNotFound(name.to_string()))?;
        if !force {
            let mut tips = Vec::new();
            if let Some(tip) = head {
                tips.push(tip);
            }
            if let Some(upstream) = self.index.get_branch_upstream(&reference)? {
                if let Some(tip) = self.index.get_ref(&upstream_reference(&upstream))? {
                    tips.push(tip);
                }
            }
            let mut merged = false;
            for tip in tips {
                if self.is_ancestor(&target, &tip)? {
                    merged = true;
                    break;
                }
            }
            if !merged {
                return Err(TalosError::InvalidOperation(format!(
                    "branch '{name}' contains unmerged work; use -D to delete it explicitly"
                )));
            }
        }
        if !self
            .index
            .delete_branch(&reference, target, &self.effective_author(), force)?
        {
            return Err(TalosError::InvalidOperation(format!(
                "branch '{name}' changed during deletion"
            )));
        }
        self.flush_pending_ref_audit()
    }

    pub fn branch_rename(&self, old: &str, new: &str) -> Result<Hash> {
        validate_ref_name(new)?;
        self.transition(|_work| {
            self.require_idle()?;
            self.ensure_branch_available(old)?;
            let from = format!("refs/heads/{old}");
            let to = format!("refs/heads/{new}");
            let actor = self.effective_author();
            let target = self.index.rename_branch(&from, &to, &actor)?;
            if self.current_head_ref_name()?.as_deref() == Some(from.as_str()) {
                atomic_write(
                    &self.talos_dir.join(HEAD_FILE),
                    format!("ref: {to}\n").as_bytes(),
                )?;
                self.index.record_head(
                    Some(target),
                    Some(target),
                    &actor,
                    "branch_rename",
                    &format!("{old} -> {new}"),
                )?;
            }
            Ok(target)
        })
    }

    pub fn branch_set_upstream(
        &self,
        branch: &str,
        remote: &str,
        remote_branch: &str,
    ) -> Result<()> {
        validate_ref_name(remote)?;
        validate_ref_name(remote_branch)?;
        if remote.contains('/') {
            return Err(TalosError::InvalidOperation(format!(
                "invalid remote name '{remote}'"
            )));
        }
        let _guard = self.write_lock()?;
        self.index
            .set_branch_upstream(&format!("refs/heads/{branch}"), remote, remote_branch)
    }

    pub fn branch_unset_upstream(&self, branch: &str) -> Result<bool> {
        let _guard = self.write_lock()?;
        self.index
            .unset_branch_upstream(&format!("refs/heads/{branch}"))
    }

    pub fn branch_upstream(&self, branch: &str) -> Result<Option<BranchUpstream>> {
        self.index
            .get_branch_upstream(&format!("refs/heads/{branch}"))
    }

    pub fn branch_tracking(&self, branch: &str) -> Result<Option<BranchTracking>> {
        let Some(upstream) = self.branch_upstream(branch)? else {
            return Ok(None);
        };
        let mut report = BranchTracking {
            upstream,
            ahead: 0,
            behind: 0,
            diverged: false,
            upstream_missing: false,
        };
        let Some(remote) = self.index.get_ref(&upstream_reference(&report.upstream))? else {
            report.upstream_missing = true;
            return Ok(Some(report));
        };
        let local = self
            .index
            .get_ref(&format!("refs/heads/{branch}"))?
            .ok_or_else(|| TalosError::RefNotFound(branch.to_string()))?;
        if local == remote {
            return Ok(Some(report));
        }
        let local_history = self.ancestor_distances(local)?;
        let upstream_history = self.ancestor_distances(remote)?;
        report.ahead = local_history
            .keys()
            .filter(|id| !upstream_history.contains_key(id))
            .count();
        report.behind = upstream_history
            .keys()
            .filter(|id| !local_history.contains_key(id))
            .count();
        report.diverged = report.ahead > 0 && report.behind > 0;
        Ok(Some(report))
    }
}

fn upstream_reference(upstream: &BranchUpstream) -> String {
    format!("refs/remotes/{}/{}", upstream.remote, upstream.branch)
}
