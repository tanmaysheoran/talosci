use super::*;
use rusqlite::TransactionBehavior;

const LINK: &str = "WORKTREE";

#[derive(Serialize, Deserialize)]
struct Locator {
    version: u32,
    common: PathBuf,
}

#[derive(Serialize)]
pub struct WorktreeInfo {
    pub root: PathBuf,
    pub primary: bool,
    pub branch: Option<String>,
    pub snapshot_id: Option<Hash>,
}

impl TalosRepo {
    pub(super) fn worktree_common_dir(control: &Path) -> Result<PathBuf> {
        let path = control.join(LINK);
        if path.is_symlink() {
            return Err(TalosError::InvalidOperation(
                "symbolic worktree locator".into(),
            ));
        }
        match fs::read(path) {
            Ok(bytes) => {
                let link: Locator = serde_json::from_slice(&bytes)?;
                let common = link.common;
                if link.version != 1
                    || !common.is_absolute()
                    || common == control
                    || common.file_name().is_none_or(|name| name != TALOS_DIR)
                    || common.is_symlink()
                    || common.join(LINK).exists()
                    || !common.join(INDEX_FILE).is_file()
                    || !common.join(HEAD_FILE).is_file()
                {
                    return Err(TalosError::InvalidOperation(
                        "invalid linked worktree locator".into(),
                    ));
                }
                Ok(common)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(control.to_owned()),
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn registered_worktrees(&self) -> Result<Vec<(i64, PathBuf)>> {
        let mut roots = vec![(0, self.common_dir.parent().unwrap().to_owned())];
        roots.extend(
            self.index
                .worktree_rows()?
                .into_iter()
                .map(|(id, root)| (id, root.into())),
        );
        Ok(roots)
    }

    pub fn worktree_list(&self) -> Result<Vec<WorktreeInfo>> {
        let _lock = self.write_lock()?;
        self.registered_worktrees()?
            .into_iter()
            .map(|(id, root)| {
                let (branch, snapshot_id) = self.read_head_at(&root.join(TALOS_DIR))?;
                Ok(WorktreeInfo {
                    root,
                    primary: id == 0,
                    branch,
                    snapshot_id,
                })
            })
            .collect()
    }

    pub fn worktree_add(
        &self,
        path: &Path,
        revision: &str,
        detached: bool,
        lazy: bool,
    ) -> Result<WorktreeInfo> {
        let root;
        let selection;
        {
            let _lock = self.write_lock()?;
            let id = self.resolve_rev(revision)?;
            selection = if detached || revision == "HEAD" {
                id.to_hex()
            } else {
                revision.into()
            };
            let branch = selection.strip_prefix("refs/heads/").unwrap_or(&selection);
            if self
                .index
                .get_ref(&format!("refs/heads/{branch}"))?
                .is_some()
            {
                self.check_branch_occupancy(branch, None)?;
            }
            if !path.exists() {
                fs::create_dir(path)?;
            }
            root = path.canonicalize()?;
            if root
                .ancestors()
                .skip(1)
                .any(|parent| parent.join(TALOS_DIR).is_dir())
            {
                return Err(TalosError::InvalidOperation(
                    "worktrees cannot be nested".into(),
                ));
            }
            for (_, other) in self.registered_worktrees()? {
                if root.starts_with(&other) || other.starts_with(&root) {
                    return Err(TalosError::InvalidOperation(
                        "worktrees cannot be nested".into(),
                    ));
                }
            }
            if root.read_dir()?.next().transpose()?.is_some() {
                return Err(TalosError::InvalidOperation(
                    "worktree destination must be empty".into(),
                ));
            }
            let control = root.join(TALOS_DIR);
            let tx = rusqlite::Transaction::new_unchecked(
                self.index.connection(),
                TransactionBehavior::Immediate,
            )?;
            self.index
                .register_worktree(root.to_str().ok_or_else(|| {
                    TalosError::InvalidOperation("invalid worktree path".into())
                })?)?;
            fs::create_dir(&control)?;
            let result: Result<()> = (|| {
                let locator = Locator {
                    version: 1,
                    common: self.common_dir.clone(),
                };
                atomic_write(&control.join(LINK), &serde_json::to_vec(&locator)?)?;
                atomic_write(&control.join(HEAD_FILE), b"")?;
                #[cfg(unix)]
                {
                    File::open(&control)?.sync_all()?;
                    File::open(&root)?.sync_all()?;
                }
                tx.commit()?;
                Ok(())
            })();
            if result.is_err() {
                fs::remove_dir_all(control)?;
            }
            result?;
        }
        let linked = Self::open(&root)?;
        if let Err(error) = linked.checkout(&selection, lazy, false) {
            linked.worktree_remove(&root)?;
            return Err(error);
        }
        let (branch, snapshot_id) = linked.read_head()?;
        Ok(WorktreeInfo {
            root,
            primary: false,
            branch,
            snapshot_id,
        })
    }

    pub fn worktree_remove(&self, path: &Path) -> Result<()> {
        let repo = Self::open(path)?;
        if repo.index.workspace_id() == 0
            || repo.common_dir != self.common_dir
            || repo.root != path.canonicalize()?
        {
            return Err(TalosError::InvalidOperation(
                "specify a linked worktree root of this repository".into(),
            ));
        }
        let bisect = repo.bisect_lock()?;
        let _lock = repo.write_lock()?;
        repo.require_idle()?;
        repo.require_clean()?;
        if repo.talos_dir.join("BISECT").try_exists()? {
            return Err(TalosError::InvalidOperation(
                "reset the linked worktree's bisect before removal".into(),
            ));
        }
        let tx = rusqlite::Transaction::new_unchecked(
            repo.index.connection(),
            TransactionBehavior::Immediate,
        )?;
        repo.index.unregister_worktree()?;
        tx.commit()?;
        drop(bisect);
        fs::remove_dir_all(&repo.talos_dir)?;
        Ok(())
    }

    pub(in crate::repo) fn ensure_branch_available(&self, branch: &str) -> Result<()> {
        self.check_branch_occupancy(branch, Some(self.index.workspace_id()))
    }

    fn check_branch_occupancy(&self, branch: &str, except: Option<i64>) -> Result<()> {
        for (id, root) in self.registered_worktrees()? {
            if Some(id) == except {
                continue;
            }
            let control = root.join(TALOS_DIR);
            if control.join("transition").try_exists()? {
                return Err(TalosError::InvalidOperation(format!(
                    "reopen {} to recover an interrupted transition",
                    root.display()
                )));
            }
            let current = self.read_head_at(&control)?.0;
            let reserved = match fs::read(control.join("REBASE_BRANCH")) {
                Ok(bytes) => serde_json::from_slice::<BTreeSet<String>>(&bytes)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
                Err(e) => return Err(e.into()),
            };
            if current.as_deref() == Some(branch) || reserved.contains(branch) {
                return Err(TalosError::InvalidOperation(format!(
                    "branch '{branch}' is checked out at {}",
                    root.display()
                )));
            }
        }
        Ok(())
    }
}
