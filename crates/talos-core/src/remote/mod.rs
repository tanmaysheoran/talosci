//! Pluggable CAS Remote Sync Backend (`RemoteBackend` trait + `LocalFsRemote` +
//! deduplicated `push` / `pull` / `clone` engine, PLAN.md §1.4 & §4 Phase 4).
//!
//! Remote key layout (shared identically by `LocalFsRemote` and S3/R2/MinIO SigV4 adapter):
//!   - `chunks/<h[0..2]>/<h>`   — raw Zstd-framed CAS chunk blob (zero recompression)
//!   - `objects/<h[0..2]>/<h>`  — canonical JSON object (Snapshot / Tree / Artifact / Derivation)
//!   - `layouts/<h[0..2]>/<h>`  — canonical `Layout` JSON (including `mesh-cells-v1` cells)
//!   - `refs/heads/<branch>`    — 64-hex snapshot hash

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cas::Hash;
use crate::error::{Result, TalosError};
use crate::repo::TalosRepo;

mod download;
mod filesystem;
mod push;
mod ssh;

pub(crate) use download::{download_revision, download_with_selection, Selection};
pub use filesystem::LocalFsRemote;
pub(crate) use push::{push_branch, upload_inventory};
pub use push::{push_to_backend, push_to_backend_with_lease};
pub use ssh::{serve_ssh, SshRemote};

/// Pluggable object/chunk remote storage backend.
pub trait RemoteBackend {
    fn exists(&self, key: &str) -> Result<bool>;
    fn get(&self, key: &str) -> Result<Vec<u8>>;
    fn put(&self, key: &str, data: &[u8]) -> Result<()>;

    /// Establish that a key found by `exists` will survive before a reference depends on it.
    ///
    /// The default accepts the transport's own storage contract.
    fn confirm_for_publication(&self, _key: &str) -> Result<()> {
        Ok(())
    }

    /// Confirm several reused keys. Adapters may share barriers between keys in one call.
    fn confirm_all_for_publication(&self, keys: &[String]) -> Result<()> {
        keys.iter()
            .try_for_each(|key| self.confirm_for_publication(key))
    }

    fn list_refs(&self) -> Result<BTreeMap<String, Hash>>;
    fn get_ref(&self, ref_name: &str) -> Result<Option<Hash>>;
    fn get_tag(&self, _name: &str) -> Result<Option<crate::index::TagInfo>> {
        Err(TalosError::InvalidOperation(
            "remote does not support annotated tags".into(),
        ))
    }
    fn put_tag(&self, _tag: &crate::index::TagInfo) -> Result<()> {
        Err(TalosError::InvalidOperation(
            "remote does not support annotated tags".into(),
        ))
    }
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
    let acquired = download_revision(repo, backend, remote_name, clean_branch, tip, lazy)?;
    if !repo.record_tracking_ref(
        remote_name,
        clean_branch,
        tracking_before.as_ref(),
        &tip,
        &acquired.proven,
    )? {
        return Err(TalosError::InvalidOperation(format!(
            "tracking ref '{tracking_name}' changed during fetch"
        )));
    }
    Ok(acquired.report)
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

pub(crate) fn validate_ref(name: &str) -> Result<()> {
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
