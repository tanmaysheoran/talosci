use super::*;
use crate::cas::durability::{checkpoint, Event};
use crate::remote::{download_with_selection, validate_ref, Selection};

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Promises {
    pub(crate) parents: BTreeMap<Hash, BTreeSet<Hash>>,
    pub(crate) chunks: BTreeSet<Hash>,
    pub(crate) depth: BTreeMap<String, usize>,
    #[serde(default)]
    filtered: BTreeSet<String>,
}

impl Promises {
    pub(crate) fn read(directory: &Path) -> Result<Self> {
        match fs::read(directory.join("promises-v1.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self, directory: &Path) -> Result<()> {
        let file = directory.join("promises-v1.json");
        atomic_write(&file, &serde_json::to_vec(self)?)?;
        checkpoint(Event::PromisesSaved, &file)
    }

    fn with_additions(&self, next: &Self) -> Self {
        let mut union = self.clone();
        union.chunks.extend(&next.chunks);
        for (child, parents) in &next.parents {
            union.parents.entry(*child).or_default().extend(parents);
        }
        union
    }

    pub(crate) fn parent(&self, child: &Hash, parent: &Hash) -> bool {
        self.parents
            .get(child)
            .is_some_and(|set| set.contains(parent))
    }

    pub(in crate::repo) fn require_depth(depth: Option<usize>) -> Result<()> {
        if depth == Some(0) {
            return Err(invalid("fetch depth must be positive"));
        }
        Ok(())
    }

    pub(in crate::repo) fn selection(
        &self,
        tracking: &str,
        depth: Option<usize>,
        blobless: bool,
        deepen: bool,
    ) -> Result<(Option<usize>, bool)> {
        if !deepen {
            return Ok((depth, blobless));
        }
        let depth = match (depth, self.depth.get(tracking)) {
            (Some(extra), Some(previous)) => Some(
                previous
                    .checked_add(extra)
                    .ok_or_else(|| invalid("depth overflow"))?,
            ),
            (Some(_), None) => return Err(invalid("tracking history is not shallow")),
            (None, _) => None,
        };
        let inherited = depth.is_some() && self.filtered.contains(tracking);
        Ok((depth, blobless || inherited))
    }

    pub(in crate::repo) fn record_policy(
        &mut self,
        tracking: &str,
        depth: Option<usize>,
        blobless: bool,
    ) {
        if blobless {
            self.filtered.insert(tracking.to_owned());
        } else {
            self.filtered.remove(tracking);
        }
        match depth {
            Some(depth) => {
                self.depth.insert(tracking.to_owned(), depth);
            }
            None => {
                self.depth.remove(tracking);
            }
        }
    }
}

impl TalosRepo {
    pub(in crate::repo) fn promises(&self) -> Result<Promises> {
        Promises::read(&self.common_dir)
    }

    pub(crate) fn save_promise_additions(&self, next: &Promises) -> Result<()> {
        self.promises()?.with_additions(next).save(&self.common_dir)
    }

    fn holds_snapshot(&self, id: &Hash) -> Result<bool> {
        Ok(self.has_raw_blob("object", id)? && self.index.has_snapshot(id)?)
    }

    pub(in crate::repo) fn is_deferred_parent(
        &self,
        promises: &Promises,
        child: &Hash,
        parent: &Hash,
    ) -> Result<bool> {
        Ok(promises.parent(child, parent) && !self.holds_snapshot(parent)?)
    }

    pub(in crate::repo) fn is_incomplete<'a>(
        &self,
        promised: impl IntoIterator<Item = &'a Hash>,
    ) -> Result<bool> {
        for parent in promised {
            if !self.holds_snapshot(parent)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(in crate::repo) fn is_filtered(
        &self,
        entry: &TreeEntry,
        promises: &Promises,
    ) -> Result<bool> {
        if promises.chunks.is_empty() {
            return Ok(false);
        }
        let artifact = self.get_artifact(&entry.artifact_id)?;
        let layout = self.load_layout(&artifact.content_hash)?;
        for chunk in layout.referenced_chunks() {
            if promises.chunks.contains(&chunk) && !self.has_raw_blob("chunk", &chunk)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn confirm_retired_promises(&self, previous: &Promises, next: &Promises) -> Result<()> {
        let chunks: Vec<Hash> = previous.chunks.difference(&next.chunks).copied().collect();
        self.chunks.confirm(&chunks)?;
        let parents: BTreeSet<Hash> = previous
            .parents
            .iter()
            .flat_map(|(child, parents)| {
                parents
                    .iter()
                    .filter(move |parent| !next.parent(child, parent))
            })
            .copied()
            .collect();
        self.objects
            .confirm(&parents.into_iter().collect::<Vec<_>>())
    }

    pub fn fetch_subset(
        &self,
        remote: &str,
        branch: &str,
        depth: Option<usize>,
        blobless: bool,
        deepen: bool,
    ) -> Result<SyncReport> {
        let ref_name = format!("refs/heads/{branch}");
        validate_ref(&ref_name)?;
        Promises::require_depth(depth)?;
        let tracking = format!("refs/remotes/{remote}/{branch}");
        let _guard = self.write_lock()?;
        let expected = self.get_ref(&tracking)?;
        let backend = self.native_remote_backend(remote, false)?;
        let tip = if deepen {
            expected.ok_or_else(|| invalid("no tracking snapshot to deepen; fetch first"))?
        } else {
            backend
                .get_ref(&ref_name)?
                .ok_or(TalosError::RefNotFound(ref_name))?
        };
        let previous = self.promises()?;
        let mut promises = previous.clone();
        let (depth, blobless) = previous.selection(&tracking, depth, blobless, deepen)?;
        let selection = Selection {
            depth,
            blobless,
            promises: &mut promises,
        };
        let acquired =
            download_with_selection(self, &*backend, remote, branch, tip, false, Some(selection))?;
        promises.record_policy(&tracking, depth, blobless);
        self.publish_subset(&previous, promises, &acquired.snapshots, || {
            acquired.index(self)
        })?;
        if !self.record_tracking_ref(remote, branch, expected.as_ref(), &tip, &acquired.proven)? {
            return Err(invalid(format!(
                "tracking ref '{tracking}' changed during fetch"
            )));
        }
        Ok(acquired.report)
    }

    pub(in crate::repo) fn publish_subset(
        &self,
        previous: &Promises,
        mut promises: Promises,
        snapshots: &BTreeSet<Hash>,
        index: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let mut absent = BTreeSet::new();
        for parent in promises.parents.values().flatten() {
            if snapshots.contains(parent) {
                continue;
            }
            if self.holds_snapshot(parent)? {
                self.confirm_snapshot(parent, Scope::Tracking)?;
            } else {
                absent.insert(*parent);
            }
        }
        promises.parents.retain(|_, parents| {
            parents.retain(|parent| absent.contains(parent));
            !parents.is_empty()
        });
        for chunk in std::mem::take(&mut promises.chunks) {
            if !self.has_raw_blob("chunk", &chunk)? {
                promises.chunks.insert(chunk);
            }
        }
        self.save_promise_additions(&promises)?;
        index()?;
        self.confirm_retired_promises(previous, &promises)?;
        promises.save(&self.common_dir)
    }

    pub fn clone_subset(
        source: &str,
        dest: &Path,
        branch: &str,
        depth: Option<usize>,
        blobless: bool,
    ) -> Result<SyncReport> {
        let source = if is_network_url(source) {
            source.to_owned()
        } else {
            format!(
                "file://{}",
                strip_file_url(source).canonicalize()?.display()
            )
        };
        new_directory(dest, |root| {
            let mut repo = Self::init(root, false)?;
            fs::remove_file(root.join(".talosignore"))?;
            repo.remote_add("origin", &source, None, None)?;
            let report = repo.fetch_subset("origin", branch, depth, blobless, false)?;
            repo.integrate_fast_forward(branch, report.snapshot_id, false)?;
            if branch != "main" {
                repo.checkout(branch, false, false)?;
            }
            repo.branch_set_upstream(branch, "origin", branch)?;
            Ok(report)
        })
    }
}
