use super::push::add_bytes;
use super::*;
use crate::cas::Layout;
use crate::objects::{Artifact, Derivation, Hydration, Snapshot, Tree};
use crate::repo::{Promises, Proven};
use std::collections::{BTreeSet, VecDeque};

const LAYOUT_BATCH_BYTES: usize = 16 << 20;

pub(crate) struct Selection<'a> {
    pub depth: Option<usize>,
    pub blobless: bool,
    pub promises: &'a mut Promises,
}

pub(crate) fn download_revision(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    name: &str,
    tip: Hash,
    lazy: bool,
) -> Result<Acquired> {
    let acquired = download_with_selection(repo, backend, remote_name, name, tip, lazy, None)?;
    acquired.index(repo)?;
    Ok(acquired)
}

#[must_use]
pub(crate) struct Acquired {
    pub(crate) report: SyncReport,
    pub(crate) proven: Proven,
    pub(crate) snapshots: BTreeSet<Hash>,
    derivations: BTreeSet<Hash>,
}

impl Acquired {
    pub(crate) fn index(&self, repo: &TalosRepo) -> Result<()> {
        for id in &self.snapshots {
            repo.index_confirmed_snapshot(id)?;
        }
        for id in &self.derivations {
            repo.index_confirmed_derivation(id)?;
        }
        Ok(())
    }
}

pub(crate) fn download_with_selection(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    name: &str,
    tip: Hash,
    lazy: bool,
    mut selection: Option<Selection<'_>>,
) -> Result<Acquired> {
    let mut transfer = Download {
        repo,
        backend,
        reused: Proven::default(),
        proven: Proven::default(),
        artifacts: BTreeMap::new(),
        arrived: Vec::new(),
        arrived_bytes: 0,
        report: SyncReport {
            direction: "fetch".into(),
            remote: remote_name.into(),
            branch: name.into(),
            snapshot_id: tip,
            objects_transferred: 0,
            objects_skipped: 0,
            layouts_transferred: 0,
            layouts_skipped: 0,
            chunks_transferred: 0,
            chunks_skipped: 0,
            lazy_chunks_deferred: 0,
            bytes_transferred: 0,
            bytes_deduplicated: 0,
        },
    };
    let mut snapshots = BTreeSet::new();
    let mut derivations = BTreeSet::new();
    let mut pending = VecDeque::from([(tip, 1)]);
    let mut layouts = BTreeMap::<Hash, (u64, bool)>::new();
    let blobless = selection.as_ref().is_some_and(|mode| mode.blobless);

    while let Some((id, level)) = pending.pop_front() {
        if !snapshots.insert(id) {
            continue;
        }
        let (snapshot, _): (Snapshot, _) = transfer.object(&id, "snapshot")?;
        for parent in snapshot.parents {
            if let Some(mode) = &mut selection {
                if mode.depth.is_some_and(|depth| level >= depth) {
                    mode.promises.parents.entry(id).or_default().insert(parent);
                    continue;
                }
            }
            pending.push_back((parent, level + 1));
        }
        let (tree, _): (Tree, _) = transfer.object(&snapshot.tree_id, "tree")?;
        for entry in tree.entries {
            let artifact = transfer.artifact(&entry.artifact_id)?;
            let defer = blobless || (lazy && entry.hydration == Hydration::Lazy);
            add_layout(&mut layouts, artifact, defer)?;
        }
        for id in snapshot.derivations {
            if derivations.insert(id) {
                let (record, _): (Derivation, _) = transfer.object(&id, "derivation")?;
                for id in record.inputs.values().chain(record.outputs.values()) {
                    add_layout(&mut layouts, transfer.artifact(id)?, blobless)?;
                }
            }
        }
    }

    let mut layouts: Vec<_> = layouts.into_iter().collect();
    layouts.sort_by_key(|&(_, (_, defer))| defer);
    let mut seen_chunks = BTreeSet::new();
    for (content, (size, defer)) in layouts {
        let (layout, pending_layout_raw) = transfer.resolve_layout(&content, size, defer)?;
        for chunk in layout.referenced_chunks() {
            if !seen_chunks.insert(chunk) {
                continue;
            }
            if transfer.chunk(&chunk, defer)? {
                if let Some(mode) = &mut selection {
                    mode.promises.chunks.insert(chunk);
                }
            }
        }
        if let Some(raw) = pending_layout_raw {
            transfer.arrived_bytes += raw.len();
            transfer.arrived.push((content, raw));
        }
        if selection.is_none() || transfer.arrived_bytes > LAYOUT_BATCH_BYTES {
            transfer.select_layouts(selection.as_ref().map(|mode| &*mode.promises))?;
        }
    }
    transfer.select_layouts(selection.as_ref().map(|mode| &*mode.promises))?;
    transfer.confirm_reused()?;
    Ok(Acquired {
        report: transfer.report,
        proven: transfer.proven,
        snapshots,
        derivations,
    })
}

fn add_layout(
    layouts: &mut BTreeMap<Hash, (u64, bool)>,
    (content, size): (Hash, u64),
    defer: bool,
) -> Result<()> {
    let prior = layouts.entry(content).or_insert((size, defer));
    if prior.0 != size {
        return Err(TalosError::InvalidOperation(format!(
            "inconsistent artifact size for {content}"
        )));
    }
    prior.1 &= defer;
    Ok(())
}

struct Download<'a> {
    repo: &'a TalosRepo,
    backend: &'a dyn RemoteBackend,
    reused: Proven,
    proven: Proven,
    artifacts: BTreeMap<Hash, (Hash, u64, u64)>,
    arrived: Vec<(Hash, Vec<u8>)>,
    arrived_bytes: usize,
    report: SyncReport,
}

impl Download<'_> {
    fn select_layouts(&mut self, promises: Option<&Promises>) -> Result<()> {
        let arrived = std::mem::take(&mut self.arrived);
        self.arrived_bytes = 0;
        if let Some(promises) = promises.filter(|_| !arrived.is_empty()) {
            self.repo.save_promise_additions(promises)?;
        }
        for (content, raw) in arrived {
            self.repo.import_locked_blob("layout", &content, &raw)?;
            self.proven.layouts.insert(content);
            self.report.layouts_transferred += 1;
            add_bytes(&mut self.report.bytes_transferred, raw.len() as u64)?;
        }
        Ok(())
    }

    fn confirm_reused(&mut self) -> Result<()> {
        let reused = std::mem::take(&mut self.reused);
        for (kind, ids, proven) in [
            ("chunk", reused.chunks, &mut self.proven.chunks),
            ("object", reused.objects, &mut self.proven.objects),
            ("layout", reused.layouts, &mut self.proven.layouts),
        ] {
            let unproven: Vec<Hash> = ids.difference(proven).copied().collect();
            for batch in unproven.chunks(crate::cas::CONFIRM_BATCH) {
                self.repo.confirm_raw_blobs(kind, batch)?;
            }
            proven.extend(unproven);
        }
        Ok(())
    }

    fn artifact(&mut self, id: &Hash) -> Result<(Hash, u64)> {
        if let Some(&(content, size, length)) = self.artifacts.get(id) {
            self.report.objects_skipped += 1;
            add_bytes(&mut self.report.bytes_deduplicated, length)?;
            return Ok((content, size));
        }
        let (artifact, length): (Artifact, _) = self.object(id, "artifact")?;
        let content = artifact.content_hash;
        let size = artifact.size_bytes;
        if self.artifacts.len() < 8192 {
            self.artifacts.insert(*id, (content, size, length));
        }
        Ok((content, size))
    }

    fn object<T: serde::de::DeserializeOwned>(
        &mut self,
        id: &Hash,
        kind: &str,
    ) -> Result<(T, u64)> {
        let raw = if self.repo.has_raw_blob("object", id)? {
            let raw = self.repo.export_raw_blob("object", id)?;
            let actual = Hash::of_bytes(&raw);
            if actual != *id {
                return Err(TalosError::ChunkCorrupted {
                    expected: id.to_hex(),
                    actual: actual.to_hex(),
                });
            }
            self.reused.objects.insert(*id);
            self.report.objects_skipped += 1;
            add_bytes(&mut self.report.bytes_deduplicated, raw.len() as u64)?;
            raw
        } else {
            let raw = self.backend.get(&object_key(id))?;
            self.repo.import_locked_blob("object", id, &raw)?;
            self.proven.objects.insert(*id);
            self.report.objects_transferred += 1;
            add_bytes(&mut self.report.bytes_transferred, raw.len() as u64)?;
            raw
        };
        #[derive(Deserialize)]
        struct Header<'a> {
            #[serde(rename = "type")]
            kind: &'a str,
        }
        if serde_json::from_slice::<Header<'_>>(&raw)?.kind != kind {
            return Err(TalosError::InvalidOperation(format!(
                "expected {kind} object {id}"
            )));
        }
        Ok((serde_json::from_slice(&raw)?, raw.len() as u64))
    }

    fn resolve_layout(
        &mut self,
        id: &Hash,
        size: u64,
        defer: bool,
    ) -> Result<(Layout, Option<Vec<u8>>)> {
        if let Some((local, length)) = self.repo.load_transfer_layout(id)? {
            if local.size_bytes != size {
                return Err(TalosError::InvalidOperation(format!(
                    "layout size does not match artifact {id}"
                )));
            }
            let local_satisfiable = if defer {
                true
            } else {
                let mut ok = true;
                for chunk in local.referenced_chunks() {
                    if !self.repo.has_raw_blob("chunk", &chunk)?
                        && !self.backend.exists(&chunk_key(&chunk))?
                    {
                        ok = false;
                        break;
                    }
                }
                ok
            };
            if local_satisfiable {
                self.reused.layouts.insert(*id);
                self.report.layouts_skipped += 1;
                add_bytes(&mut self.report.bytes_deduplicated, length)?;
                return Ok((local, None));
            }
        }
        let raw = self.backend.get(&layout_key(id))?;
        let remote: Layout = serde_json::from_slice(&raw)?;
        if remote.content_hash != *id {
            return Err(TalosError::ContentHashMismatch {
                expected: id.to_hex(),
                actual: remote.content_hash.to_hex(),
            });
        }
        if remote.size_bytes != size {
            return Err(TalosError::InvalidOperation(format!(
                "layout size does not match artifact {id}"
            )));
        }
        remote.validate()?;
        Ok((remote, Some(raw)))
    }

    fn chunk(&mut self, id: &Hash, defer: bool) -> Result<bool> {
        if let Some(length) = self.repo.stored_chunk_length(id)? {
            self.reused.chunks.insert(*id);
            self.report.chunks_skipped += 1;
            add_bytes(&mut self.report.bytes_deduplicated, length)?;
        } else if defer {
            self.report.lazy_chunks_deferred += 1;
            return Ok(true);
        } else {
            let raw = self.backend.get(&chunk_key(id))?;
            self.repo.import_locked_blob("chunk", id, &raw)?;
            self.proven.chunks.insert(*id);
            self.report.chunks_transferred += 1;
            add_bytes(&mut self.report.bytes_transferred, raw.len() as u64)?;
        }
        Ok(false)
    }
}
