use super::*;
use crate::remote::{download_with_selection, validate_ref, Selection};

#[derive(Default, Serialize, Deserialize)]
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
        atomic_write(
            &directory.join("promises-v1.json"),
            &serde_json::to_vec(self)?,
        )
    }

    pub(crate) fn parent(&self, child: &Hash, parent: &Hash) -> bool {
        self.parents
            .get(child)
            .is_some_and(|set| set.contains(parent))
    }
}

impl TalosRepo {
    pub(in crate::repo) fn promises(&self) -> Result<Promises> {
        Promises::read(&self.common_dir)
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
        Ok(layout
            .referenced_chunks()
            .iter()
            .any(|chunk| promises.chunks.contains(chunk) && !self.chunks.exists(chunk)))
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
        if depth == Some(0) {
            return Err(invalid("fetch depth must be positive"));
        }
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
        let mut promises = self.promises()?;
        let depth = if deepen {
            match (depth, promises.depth.get(&tracking)) {
                (Some(extra), Some(previous)) => Some(
                    previous
                        .checked_add(extra)
                        .ok_or_else(|| invalid("depth overflow"))?,
                ),
                (Some(_), None) => return Err(invalid("tracking history is not shallow")),
                (None, _) => None,
            }
        } else {
            depth
        };
        let blobless =
            blobless || (deepen && depth.is_some() && promises.filtered.contains(&tracking));
        let selection = Selection {
            depth,
            blobless,
            promises: &mut promises,
        };
        let report =
            download_with_selection(self, &*backend, remote, branch, tip, false, Some(selection))?;
        if blobless {
            promises.filtered.insert(tracking.clone());
        } else {
            promises.filtered.remove(&tracking);
        }
        match depth {
            Some(depth) => {
                promises.depth.insert(tracking.clone(), depth);
            }
            None => {
                promises.depth.remove(&tracking);
            }
        }
        promises.parents.retain(|_, parents| {
            parents.retain(|parent| !self.objects.exists(parent));
            !parents.is_empty()
        });
        promises.chunks.retain(|chunk| !self.chunks.exists(chunk));
        promises.save(&self.common_dir)?;
        if !self.record_remote_ref(remote, branch, expected.as_ref(), &tip)? {
            return Err(invalid(format!(
                "tracking ref '{tracking}' changed during fetch"
            )));
        }
        Ok(report)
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
