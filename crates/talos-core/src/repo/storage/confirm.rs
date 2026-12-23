use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::repo) enum Scope {
    Local,
    Tracking,
}

#[derive(Debug, Default)]
pub(crate) struct Proven {
    pub(crate) objects: BTreeSet<Hash>,
    pub(crate) layouts: BTreeSet<Hash>,
    pub(crate) chunks: BTreeSet<Hash>,
}

pub(in crate::repo) struct Confirmation<'a> {
    repo: &'a TalosRepo,
    proven: Option<&'a Proven>,
    scope: Scope,
    history: PublishedHistory<'a>,
    lazy_artifacts: Option<BTreeSet<Hash>>,
    objects: BTreeSet<Hash>,
    contents: BTreeMap<Hash, u64>,
    chunks: BTreeMap<Hash, bool>,
}

struct PublishedHistory<'a> {
    repo: &'a TalosRepo,
    promises: Promises,
    known: BTreeSet<Hash>,
    pending: VecDeque<Hash>,
}

impl<'a> PublishedHistory<'a> {
    fn new(repo: &'a TalosRepo) -> Result<Self> {
        let mut known: BTreeSet<Hash> = repo
            .index
            .list_refs(None)?
            .into_iter()
            .map(|row| row.target_snapshot_id)
            .collect();
        known.extend(repo.read_head()?.1);
        let pending = known.iter().copied().collect();
        Ok(Self {
            repo,
            promises: repo.promises()?,
            known,
            pending,
        })
    }

    fn advance(&mut self) -> Result<bool> {
        let Some(id) = self.pending.pop_front() else {
            return Ok(false);
        };
        if !self.repo.has_raw_blob("object", &id)? {
            return Ok(true);
        }
        for parent in self.repo.objects.get::<Snapshot>(&id)?.parents {
            if self.repo.is_deferred_parent(&self.promises, &id, &parent)? {
                continue;
            }
            if self.known.insert(parent) {
                self.pending.push_back(parent);
            }
        }
        Ok(true)
    }

    fn contains(&mut self, id: &Hash) -> Result<bool> {
        if self.known.contains(id) {
            return Ok(true);
        }
        if !self.repo.index.has_snapshot(id)? {
            return Ok(false);
        }
        while self.advance()? {
            if self.known.contains(id) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn lazy_artifacts(&mut self) -> Result<BTreeSet<Hash>> {
        while self.advance()? {}
        let mut trees = BTreeSet::new();
        let mut lazy = BTreeSet::new();
        for id in &self.known {
            if !self.repo.objects.exists(id) {
                continue;
            }
            let snapshot: Snapshot = self.repo.objects.get(id)?;
            if trees.insert(snapshot.tree_id) {
                lazy.extend(
                    self.repo
                        .objects
                        .get::<Tree>(&snapshot.tree_id)?
                        .entries
                        .into_iter()
                        .filter(|entry| entry.hydration == Hydration::Lazy)
                        .map(|entry| entry.artifact_id),
                );
            }
        }
        Ok(lazy)
    }
}

impl<'a> Confirmation<'a> {
    pub(in crate::repo) fn new(repo: &'a TalosRepo, scope: Scope) -> Result<Self> {
        Ok(Self {
            repo,
            proven: None,
            scope,
            history: PublishedHistory::new(repo)?,
            lazy_artifacts: None,
            objects: BTreeSet::new(),
            contents: BTreeMap::new(),
            chunks: BTreeMap::new(),
        })
    }

    pub(in crate::repo) fn beyond(mut self, proven: &'a Proven) -> Self {
        self.proven = Some(proven);
        self
    }

    fn may_be_absent(&mut self, artifact_id: &Hash, hydration: Hydration) -> Result<bool> {
        if hydration != Hydration::Lazy {
            return Ok(false);
        }
        if self.scope == Scope::Tracking {
            return Ok(true);
        }
        if self.lazy_artifacts.is_none() {
            self.lazy_artifacts = Some(self.history.lazy_artifacts()?);
        }
        Ok(self
            .lazy_artifacts
            .as_ref()
            .is_some_and(|known| known.contains(artifact_id)))
    }

    pub(in crate::repo) fn artifact(
        &mut self,
        artifact_id: &Hash,
        hydration: Hydration,
    ) -> Result<()> {
        let artifact = self.repo.get_artifact(artifact_id)?;
        self.objects.insert(*artifact_id);
        let layout = self.repo.load_layout(&artifact.content_hash)?;
        if layout.size_bytes != artifact.size_bytes {
            return Err(TalosError::InvalidOperation(format!(
                "layout size does not match artifact {artifact_id}"
            )));
        }
        if self
            .contents
            .insert(artifact.content_hash, artifact.size_bytes)
            .is_some_and(|size| size != artifact.size_bytes)
        {
            return Err(TalosError::InvalidOperation(format!(
                "inconsistent artifact size for {}",
                artifact.content_hash
            )));
        }
        self.layout(&artifact.content_hash)?;
        for chunk in layout.referenced_chunks() {
            let deferred = !self.repo.has_raw_blob("chunk", &chunk)?
                && (self.history.promises.chunks.contains(&chunk)
                    || self.may_be_absent(artifact_id, hydration)?);
            *self.chunks.entry(chunk).or_insert(deferred) &= deferred;
        }
        Ok(())
    }

    fn layout(&mut self, content_hash: &Hash) -> Result<()> {
        if self
            .proven
            .is_some_and(|proven| proven.layouts.contains(content_hash))
        {
            return Ok(());
        }
        let row = self
            .repo
            .index
            .get_layout(content_hash)?
            .ok_or_else(|| TalosError::LayoutNotFound(content_hash.to_hex()))?;
        self.objects.insert(row.layout_id);
        Ok(())
    }

    pub(in crate::repo) fn derivation(&mut self, id: &Hash) -> Result<()> {
        if !self.objects.insert(*id) {
            return Ok(());
        }
        let record: Derivation = self.repo.objects.get(id)?;
        self.derivation_artifacts(&record)
    }

    pub(in crate::repo) fn derivation_artifacts(&mut self, record: &Derivation) -> Result<()> {
        let hydration = match self.scope {
            Scope::Local => Hydration::Lazy,
            Scope::Tracking => Hydration::Eager,
        };
        for artifact in record.inputs.values().chain(record.outputs.values()) {
            self.artifact(artifact, hydration)?;
        }
        Ok(())
    }

    pub(in crate::repo) fn snapshot(&mut self, target: &Hash) -> Result<()> {
        let mut pending = vec![*target];
        let mut entries = HashSet::new();
        while let Some(id) = pending.pop() {
            if self.objects.contains(&id) || self.history.contains(&id)? {
                continue;
            }
            let snapshot: Snapshot = self.repo.objects.get(&id)?;
            self.objects.extend([id, snapshot.tree_id]);
            let mut inherited = HashSet::new();
            for parent in &snapshot.parents {
                if self
                    .repo
                    .is_deferred_parent(&self.history.promises, &id, parent)?
                {
                    continue;
                }
                if self.history.contains(parent)? {
                    inherited.extend(
                        self.repo
                            .entries(Some(*parent))?
                            .into_values()
                            .map(|entry| (entry.artifact_id, entry.hydration)),
                    );
                }
                pending.push(*parent);
            }
            let tree: Tree = self.repo.objects.get(&snapshot.tree_id)?;
            for entry in tree.entries {
                let key = (entry.artifact_id, entry.hydration);
                if !inherited.contains(&key) && entries.insert(key) {
                    self.artifact(&entry.artifact_id, entry.hydration)?;
                }
            }
            for derivation in &snapshot.derivations {
                self.derivation(derivation)?;
            }
        }
        Ok(())
    }

    pub(in crate::repo) fn finish(self) -> Result<()> {
        let chunks: Vec<Hash> = self
            .chunks
            .into_iter()
            .filter_map(|(chunk, deferred)| (!deferred).then_some(chunk))
            .filter(|chunk| {
                self.proven
                    .is_none_or(|proven| !proven.chunks.contains(chunk))
            })
            .collect();
        self.repo.chunks.confirm(&chunks)?;
        let objects: Vec<Hash> = self
            .objects
            .into_iter()
            .filter(|id| {
                self.proven
                    .is_none_or(|proven| !proven.objects.contains(id))
            })
            .collect();
        self.repo.objects.confirm(&objects)
    }
}

impl TalosRepo {
    pub(in crate::repo) fn confirm_snapshot(&self, target: &Hash, scope: Scope) -> Result<()> {
        let mut graph = Confirmation::new(self, scope)?;
        graph.snapshot(target)?;
        graph.finish()
    }

    /// Verify stored keys and their directory entries before publishing a graph that reuses them.
    ///
    /// `kind` is `chunk`, `object` or `layout`. A layout is named by its content hash.
    pub fn confirm_raw_blobs(&self, kind: &str, ids: &[Hash]) -> Result<()> {
        if ids.len() > crate::cas::CONFIRM_BATCH {
            return Err(TalosError::InvalidOperation(format!(
                "confirm at most {} keys at once",
                crate::cas::CONFIRM_BATCH
            )));
        }
        match kind {
            "chunk" => self.chunks.confirm(ids),
            "object" => self.objects.confirm(ids),
            "layout" => {
                let mut layouts = Vec::with_capacity(ids.len());
                for id in ids {
                    self.load_layout(id)?;
                    let row = self
                        .index
                        .get_layout(id)?
                        .ok_or_else(|| TalosError::LayoutNotFound(id.to_hex()))?;
                    layouts.push(row.layout_id);
                }
                self.objects.confirm(&layouts)
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }
}
