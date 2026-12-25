//! Core Talos VCS repository engine (`init`, `status`, `add`, `commit`, `log`, `branch`,
//! `checkout`, `hydrate`, `diff`, `merge`, `resolve`, `lock`, `unlock`, `lineage`, `gc`,
//! and `mesh` inspect/verify/preview).

pub mod config;
pub mod ignore;
mod polymesh_delta;

mod audit;
mod diff;
mod integrity;
mod interchange;
pub use integrity::IntegrityReport;
pub(crate) use interchange::Promises;
pub use interchange::{ComponentPin, GitReport, SignatureRecord};
mod gc;
mod history;
mod lifecycle;
mod lineage;
mod linked_trees;
pub use linked_trees::WorktreeInfo;
mod locks;
mod paths;
mod settings;
pub use history::{parse_cutoff, BranchTracking};
mod workspace;
use workspace::Workspace;
mod merge;
pub use merge::polymesh::{
    CandidateDescriptor, CandidateOutputEntry, ExportedMeshInputs, MergeReportV2, MeshGroupSummary,
    MeshMergeReport, MeshOutcome, MeshPreviewPayload, MeshRegionsPage,
};
mod storage;
pub(crate) use storage::Proven;
use storage::{ChunkOrigin, Confirmation, Scope};
mod sync;
pub use sync::*;
mod types;
pub use types::*;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::Utc;
use memmap2::Mmap;
use serde::{Deserialize, Serialize};

use crate::audit::{AuditLedger, AuditSummaryReport, AuditVerifyReport, NewAuditEvent};
use crate::cas::polymesh_delta::PolyMeshDecoder;
use crate::cas::{
    atomic_write, durability, ChunkSource, FsChunkStore, FsObjectStore, Hash, Layout, LayoutBody,
};
use crate::diff::{
    diff_structured_values, merge_structured_3way, parse_structured_bytes,
    serialize_structured_for_path, ParamDiffEntry, StructuredMergeOutcome,
};
use crate::error::{Result, TalosError};
use crate::geom::{diff_stl_layouts, MeshGeomDiff};
use crate::index::{SqliteIndex, StagingRow, WorkingStatRow};
use crate::mesh::meta::MeshSemanticMeta;
use crate::mesh::preview::{decode_preview, PreviewMesh};
use crate::mesh::{
    decode_layout, decode_layout_to_file, decode_layout_to_file_with_cache, encode_file,
    inspect_layout, ugrid, MeshCodecConfig, MeshInspectReport,
};
use crate::objects::{
    ActorType, Artifact, ArtifactKind, ConflictRecord, Derivation, GateSummary, Hydration,
    LockRecord, Snapshot, Tree, TreeEntry,
};
use crate::remote::{
    chunk_key, is_network_url, pull_from_backend, strip_file_url, LocalFsRemote, RemoteBackend,
    SyncInventory, SyncReport,
};
use crate::repo::config::{GlobalConfig, RemoteSpec, RepoConfig};
use crate::repo::ignore::{IgnoreMatcher, DEFAULT_TALOSIGNORE};

pub const TALOS_DIR: &str = ".talos";
const HEAD_FILE: &str = "HEAD";
const MERGE_HEAD_FILE: &str = "MERGE_HEAD";
const CONFIG_FILE: &str = "config.toml";
const INDEX_FILE: &str = "index.sqlite";
const AUDIT_FILE: &str = "audit/ledger.sqlite";
pub struct TalosRepo {
    root: PathBuf,
    talos_dir: PathBuf,
    common_dir: PathBuf,
    chunks: FsChunkStore,
    objects: FsObjectStore,
    index: SqliteIndex,
    audit: AuditLedger,
    config: RepoConfig,
    author_offset: Option<chrono::FixedOffset>,
}

fn matches_working_stat(
    stat: &WorkingStatRow,
    artifact_id: Hash,
    path: &Path,
    meta: &fs::Metadata,
) -> Result<bool> {
    Ok(stat.hydrated
        && stat.artifact_id == artifact_id
        && stat.size_bytes == meta.len()
        && stat.mtime_ns == file_mtime_ns(meta)
        && (meta.len() > crate::cas::SINGLE_CHUNK_THRESHOLD as u64
            || hash_file(path)? == stat.content_hash))
}

fn file_mtime_ns(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

fn hash_file(path: &Path) -> Result<Hash> {
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut f, &mut hasher)?;
    Ok(Hash(*hasher.finalize().as_bytes()))
}

fn prune_empty_parents(file_path: &Path, stop_at: &Path) {
    let mut cur = file_path.parent();
    while let Some(dir) = cur {
        if dir == stop_at {
            break;
        }
        if fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

fn mapped_file(path: &Path, size: u64) -> Result<Option<Mmap>> {
    if size == 0 {
        return Ok(None);
    }
    let file = File::open(path)?;
    Ok(Some(unsafe { Mmap::map(&file)? }))
}
pub use workspace::Stash;
