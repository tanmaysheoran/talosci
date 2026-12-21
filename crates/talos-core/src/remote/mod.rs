//! Pluggable CAS Remote Sync Backend (`RemoteBackend` trait + `LocalFsRemote` +
//! deduplicated `push` / `pull` / `clone` engine, PLAN.md §1.4 & §4 Phase 4).
//!
//! Remote key layout (shared identically by `LocalFsRemote` and S3/R2/MinIO SigV4 adapter):
//!   - `chunks/<h[0..2]>/<h>`   — raw Zstd-framed CAS chunk blob (zero recompression)
//!   - `objects/<h[0..2]>/<h>`  — canonical JSON object (Snapshot / Tree / Artifact / Derivation)
//!   - `layouts/<h[0..2]>/<h>`  — canonical `Layout` JSON (including `mesh-cells-v1` cells)
//!   - `refs/heads/<branch>`    — 64-hex snapshot hash

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cas::Hash;
use crate::error::{Result, TalosError};
use crate::objects::{Artifact, Derivation, Hydration, Snapshot, Tree};
use crate::repo::TalosRepo;

mod filesystem;
mod push;

pub use filesystem::LocalFsRemote;
pub(crate) use push::{push_branch, upload_inventory};
pub use push::{push_to_backend, push_to_backend_with_lease};

/// Pluggable object/chunk remote storage backend.
pub trait RemoteBackend {
    fn exists(&self, key: &str) -> Result<bool>;
    fn get(&self, key: &str) -> Result<Vec<u8>>;
    fn put(&self, key: &str, data: &[u8]) -> Result<()>;
    fn list_refs(&self) -> Result<BTreeMap<String, Hash>>;
    fn get_ref(&self, ref_name: &str) -> Result<Option<Hash>>;
    fn put_ref(&self, _ref_name: &str, _target: &Hash) -> Result<()> {
        Err(TalosError::InvalidOperation(
            "unconditional ref writes are disabled".into(),
        ))
    }

    fn supports_conditional_refs(&self) -> bool {
        false
    }

    fn compare_and_swap_ref(
        &self,
        _ref_name: &str,
        _expected: Option<&Hash>,
        _target: &Hash,
        _replacement_actor: Option<&str>,
    ) -> Result<()> {
        Err(TalosError::InvalidOperation(
            "remote does not support conditional ref updates".into(),
        ))
    }
}

/// Complete deduplicated set of CAS keys reachable from a snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncInventory {
    pub snapshot_id: Hash,
    pub snapshots: Vec<Hash>,
    pub objects: Vec<Hash>,
    pub layouts: Vec<Hash>,
    pub chunks: Vec<Hash>,
    pub lazy_chunks: Vec<Hash>,
}

/// Transfer & deduplication statistics returned by `push`, `pull`, and `clone`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub direction: String,
    pub remote: String,
    pub branch: String,
    pub snapshot_id: Hash,
    pub objects_transferred: usize,
    pub objects_skipped: usize,
    pub layouts_transferred: usize,
    pub layouts_skipped: usize,
    pub chunks_transferred: usize,
    pub chunks_skipped: usize,
    pub lazy_chunks_deferred: usize,
    pub bytes_transferred: u64,
    pub bytes_deduplicated: u64,
}

pub fn chunk_key(h: &Hash) -> String {
    let hex = h.to_hex();
    format!("chunks/{}/{}", &hex[..2], hex)
}

pub fn object_key(h: &Hash) -> String {
    let hex = h.to_hex();
    format!("objects/{}/{}", &hex[..2], hex)
}

pub fn layout_key(content_hash: &Hash) -> String {
    let hex = content_hash.to_hex();
    format!("layouts/{}/{}", &hex[..2], hex)
}

pub fn is_network_url(url: &str) -> bool {
    url.split_once("://")
        .is_some_and(|(scheme, _)| !scheme.eq_ignore_ascii_case("file"))
}

pub fn strip_file_url(url: &str) -> PathBuf {
    if let Some(rest) = url.strip_prefix("file://") {
        PathBuf::from(rest)
    } else {
        PathBuf::from(url)
    }
}

/// Fetch a remote branch and update its tracking ref after all required data arrives.
pub fn fetch_from_backend(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    branch: &str,
    lazy: bool,
) -> Result<SyncReport> {
    let clean_branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
    let ref_name = format!("refs/heads/{clean_branch}");
    validate_ref(&ref_name)?;
    let tracking_name = format!("refs/remotes/{remote_name}/{clean_branch}");
    let tracking_before = repo.get_ref(&tracking_name)?;
    let tip = backend
        .get_ref(&ref_name)?
        .ok_or_else(|| TalosError::RefNotFound(format!("{remote_name}/{branch}")))?;

    let _transfer_lock = repo.sync_write_lock()?;
    let report = download_revision(repo, backend, remote_name, clean_branch, tip, lazy)?;
    if !repo.record_remote_ref(remote_name, clean_branch, tracking_before.as_ref(), &tip)? {
        return Err(TalosError::InvalidOperation(format!(
            "tracking ref '{tracking_name}' changed during fetch"
        )));
    }
    Ok(report)
}

pub(crate) fn download_revision(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    name: &str,
    tip: Hash,
    lazy: bool,
) -> Result<SyncReport> {
    let mut objects_transferred = 0usize;
    let mut objects_skipped = 0usize;
    let mut layouts_transferred = 0usize;
    let mut layouts_skipped = 0usize;
    let mut chunks_transferred = 0usize;
    let mut chunks_skipped = 0usize;
    let mut lazy_chunks_deferred = 0usize;
    let mut bytes_transferred = 0u64;
    let mut bytes_deduplicated = 0u64;

    let mut visited_snaps: BTreeSet<Hash> = BTreeSet::new();
    let mut snap_queue: Vec<Hash> = vec![tip];
    let mut fetched_snaps: Vec<Hash> = Vec::new();
    let mut fetched_derivs: Vec<Hash> = Vec::new();
    let mut needed_layouts: BTreeSet<(Hash, bool)> = BTreeSet::new();

    let mut ensure_object = |h: &Hash| -> Result<Vec<u8>> {
        if repo.has_raw_blob("object", h)? {
            objects_skipped += 1;
            let raw = repo.export_raw_blob("object", h)?;
            bytes_deduplicated += raw.len() as u64;
            Ok(raw)
        } else {
            let raw = backend.get(&object_key(h))?;
            repo.import_raw_blob("object", h, &raw)?;
            objects_transferred += 1;
            bytes_transferred += raw.len() as u64;
            Ok(raw)
        }
    };

    while let Some(sid) = snap_queue.pop() {
        if !visited_snaps.insert(sid) {
            continue;
        }
        let raw_snap = ensure_object(&sid)?;
        let snap: Snapshot = serde_json::from_slice(&raw_snap)?;
        fetched_snaps.push(sid);
        for &p in &snap.parents {
            snap_queue.push(p);
        }

        let raw_tree = ensure_object(&snap.tree_id)?;
        let tree: Tree = serde_json::from_slice(&raw_tree)?;
        for entry in &tree.entries {
            let raw_art = ensure_object(&entry.artifact_id)?;
            let art: Artifact = serde_json::from_slice(&raw_art)?;
            let defer = lazy && entry.hydration == Hydration::Lazy;
            needed_layouts.insert((art.content_hash, defer));
        }

        for did in &snap.derivations {
            let raw_d = ensure_object(did)?;
            let d: Derivation = serde_json::from_slice(&raw_d)?;
            fetched_derivs.push(*did);
            for aid in d.inputs.values().chain(d.outputs.values()) {
                let art: Artifact = serde_json::from_slice(&ensure_object(aid)?)?;
                needed_layouts.insert((art.content_hash, false));
            }
        }
    }

    let mut layout_lazy_map: BTreeMap<Hash, bool> = BTreeMap::new();
    for (ch, defer) in needed_layouts {
        layout_lazy_map
            .entry(ch)
            .and_modify(|existing| *existing = *existing && defer)
            .or_insert(defer);
    }

    let mut layouts: Vec<_> = layout_lazy_map.into_iter().collect();
    layouts.sort_by_key(|&(_, defer)| defer);
    let mut seen_chunks: BTreeSet<Hash> = BTreeSet::new();
    for (content_hash, defer_chunks) in layouts {
        let raw_layout = if repo.has_raw_blob("layout", &content_hash)? {
            layouts_skipped += 1;
            let raw = repo.export_raw_blob("layout", &content_hash)?;
            bytes_deduplicated += raw.len() as u64;
            raw
        } else {
            let raw = backend.get(&layout_key(&content_hash))?;
            repo.import_raw_blob("layout", &content_hash, &raw)?;
            layouts_transferred += 1;
            bytes_transferred += raw.len() as u64;
            raw
        };

        let layout: crate::cas::Layout = serde_json::from_slice(&raw_layout)?;
        layout.validate()?;
        for ch in layout.referenced_chunks() {
            if !seen_chunks.insert(ch) {
                continue;
            }
            if repo.has_raw_blob("chunk", &ch)? {
                chunks_skipped += 1;
                bytes_deduplicated += repo.export_raw_blob("chunk", &ch)?.len() as u64;
            } else if defer_chunks {
                lazy_chunks_deferred += 1;
            } else {
                let raw_chunk = backend.get(&chunk_key(&ch))?;
                repo.import_raw_blob("chunk", &ch, &raw_chunk)?;
                chunks_transferred += 1;
                bytes_transferred += raw_chunk.len() as u64;
            }
        }
    }

    for sid in &fetched_snaps {
        repo.index_imported_snapshot(sid)?;
    }
    for did in &fetched_derivs {
        repo.index_imported_derivation(did)?;
    }

    Ok(SyncReport {
        direction: "fetch".into(),
        remote: remote_name.into(),
        branch: name.into(),
        snapshot_id: tip,
        objects_transferred,
        objects_skipped,
        layouts_transferred,
        layouts_skipped,
        chunks_transferred,
        chunks_skipped,
        lazy_chunks_deferred,
        bytes_transferred,
        bytes_deduplicated,
    })
}

/// Fetch and safely integrate a branch using fast-forward semantics.
pub fn pull_from_backend(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    branch: &str,
    lazy: bool,
) -> Result<SyncReport> {
    let mut report = fetch_from_backend(repo, backend, remote_name, branch, lazy)?;
    let local_tip = repo.get_ref(&format!("refs/heads/{}", report.branch))?;
    if let Some(local) = local_tip {
        if local == report.snapshot_id || repo.is_ancestor(&report.snapshot_id, &local)? {
            report.direction = "pull".into();
            return Ok(report);
        }
        if !repo.is_ancestor(&local, &report.snapshot_id)? {
            return Err(TalosError::InvalidOperation(format!(
                "local branch '{}' and '{remote_name}/{}' have diverged; run `talos merge {remote_name}/{}`",
                report.branch, report.branch, report.branch
            )));
        }
    }
    repo.integrate_fast_forward(&report.branch, report.snapshot_id, lazy)?;
    report.direction = "pull".into();
    Ok(report)
}

pub(super) fn valid_key(key: &str) -> bool {
    key.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.contains(['\\', ':'])
            && !part.chars().any(char::is_control)
    })
}

fn validate_ref(name: &str) -> Result<()> {
    if valid_key(name)
        && ["refs/heads/", "refs/tags/"].into_iter().any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|tail| !tail.is_empty())
        })
    {
        return Ok(());
    }
    Err(TalosError::InvalidOperation(format!(
        "invalid remote ref '{name}'"
    )))
}
