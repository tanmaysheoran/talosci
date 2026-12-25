use super::*;

const MAX_LISTED_PATHS: usize = 65_536;
const MAX_LISTED_BYTES: usize = 8 * 1024 * 1024;

/// Dependencies of a publication target observed under one repository guard.
///
/// This result expires with that guard and does not authorize publication.
#[derive(Debug, Clone, Serialize)]
pub struct PublicationPreflight {
    pub inventory: SyncInventory,
    pub missing: Option<&'static str>,
    /// Each distinct path in the history, or nothing when there are too many to list.
    pub paths: Option<BTreeSet<String>>,
}

struct PathList {
    paths: Option<BTreeSet<String>>,
    max_paths: usize,
    remaining: usize,
}

impl PathList {
    fn new(max_paths: usize, max_bytes: usize) -> Self {
        Self {
            paths: Some(BTreeSet::new()),
            max_paths,
            remaining: max_bytes,
        }
    }

    fn add(&mut self, tree: &Tree) {
        let Some(paths) = &mut self.paths else {
            return;
        };
        for entry in &tree.entries {
            if paths.contains(&entry.path) {
                continue;
            }
            if paths.len() == self.max_paths || entry.path.len() > self.remaining {
                self.paths = None;
                return;
            }
            self.remaining -= entry.path.len();
            paths.insert(entry.path.clone());
        }
    }
}

impl TalosRepo {
    /// Collect the complete history of `target` and name the first kind with an absent key.
    pub fn preflight_publication(&self, target: &str) -> Result<PublicationPreflight> {
        let _guard = self.write_lock()?;
        let mut list = PathList::new(MAX_LISTED_PATHS, MAX_LISTED_BYTES);
        let inventory = self.collect_inventory(target, |tree| list.add(tree))?;
        let missing = self.first_missing_kind(&inventory)?;
        Ok(PublicationPreflight {
            inventory,
            missing,
            paths: list.paths,
        })
    }

    fn first_missing_kind(&self, inventory: &SyncInventory) -> Result<Option<&'static str>> {
        for (kind, keys) in [
            ("object", &inventory.objects),
            ("layout", &inventory.layouts),
            ("chunk", &inventory.chunks),
        ] {
            for key in keys {
                if !self.has_raw_blob(kind, key)? {
                    return Ok(Some(kind));
                }
            }
        }
        Ok(None)
    }
}

/// A hosted mutation may have committed before its audit receipt could be flushed.
#[derive(Debug)]
#[must_use]
pub enum HostedPublication {
    Published,
    Stale,
    AuditPending(TalosError),
}

impl TalosRepo {
    /// Confirm and index the complete hosted graph, then conditionally publish a branch, under one guard.
    pub fn publish_hosted_branch(
        &self,
        branch: &str,
        expected: Option<&Hash>,
        target: &Hash,
        actor: &str,
        force_with_lease: bool,
    ) -> Result<HostedPublication> {
        let _guard = self.write_lock()?;
        let reference = format!("refs/heads/{branch}");
        if self.index.get_ref(&reference)?.as_ref() != expected {
            return Ok(HostedPublication::Stale);
        }
        if force_with_lease {
            if matches!(branch, "main" | "master") {
                return Err(TalosError::InvalidOperation(format!(
                    "branch '{branch}' is protected"
                )));
            }
            self.ensure_branch_available(branch)?;
        }
        self.admit_hosted_graph(target, expected.filter(|_| !force_with_lease))?;
        let old = self.entries(expected.copied())?;
        let new = self.entries(Some(*target))?;
        fn identity(entry: &TreeEntry) -> (Hash, &str) {
            (entry.artifact_id, &entry.mode)
        }
        let changed = self.index.atomic_ref_change(|_| {
            for lock in self.index.list_locks()? {
                if lock.owner != actor
                    && old.get(&lock.path).map(identity) != new.get(&lock.path).map(identity)
                {
                    return Err(TalosError::PathLocked {
                        path: lock.path,
                        owner: lock.owner,
                        branch: lock.branch,
                    });
                }
            }
            if force_with_lease {
                let previous = expected.ok_or_else(|| {
                    TalosError::InvalidOperation("a lease requires an expected snapshot".into())
                })?;
                self.replace_leased_branch(branch, previous, target, actor)
            } else {
                self.index.compare_and_swap_ref_logged(
                    &reference,
                    expected,
                    target,
                    actor,
                    "remote_push",
                    "",
                )
            }
        })?;
        if !changed {
            return Ok(HostedPublication::Stale);
        }
        Ok(self.finish_hosted_publication())
    }

    /// Require complete hosted content even when the tag points to an existing lazy history.
    pub fn publish_hosted_tag(&self, tag: &crate::index::TagInfo) -> Result<HostedPublication> {
        let _guard = self.write_lock()?;
        self.admit_hosted_graph(&tag.target, None)?;
        self.index.import_tag(tag, &self.effective_author())?;
        Ok(self.finish_hosted_publication())
    }

    fn admit_hosted_graph(&self, target: &Hash, ancestor: Option<&Hash>) -> Result<()> {
        let inventory = self.collect_inventory(&target.to_hex(), |_| {})?;
        if inventory.snapshot_id != *target
            || ancestor.is_some_and(|id| !inventory.snapshots.contains(id))
        {
            return Err(TalosError::InvalidOperation(
                "invalid publication history".into(),
            ));
        }
        for (kind, keys) in [
            ("chunk", &inventory.chunks),
            ("layout", &inventory.layouts),
            ("object", &inventory.objects),
        ] {
            for batch in keys.chunks(crate::cas::CONFIRM_BATCH) {
                self.confirm_raw_blobs(kind, batch)?;
            }
        }
        for id in &inventory.snapshots {
            let snapshot: Snapshot = self.objects.get(id)?;
            for derivation in &snapshot.derivations {
                self.index_confirmed_derivation(derivation)?;
            }
            self.index_confirmed_snapshot(id)?;
        }
        Ok(())
    }

    fn finish_hosted_publication(&self) -> HostedPublication {
        match self.flush_pending_ref_audit() {
            Ok(()) => HostedPublication::Published,
            Err(error) => HostedPublication::AuditPending(error),
        }
    }
}
