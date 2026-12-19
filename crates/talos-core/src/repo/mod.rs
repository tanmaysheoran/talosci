//! Core Talos VCS repository engine (`init`, `status`, `add`, `commit`, `log`, `branch`,
//! `checkout`, `hydrate`, `diff`, `merge`, `resolve`, `lock`, `unlock`, `lineage`, `gc`,
//! and `mesh` inspect/verify/preview).

pub mod config;
pub mod ignore;
mod polymesh_delta;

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
    atomic_write, ChunkSource, FsChunkStore, FsObjectStore, Hash, Layout, LayoutBody,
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
    chunk_key, is_network_url, pull_from_backend, push_to_backend, strip_file_url, LocalFsRemote,
    RemoteBackend, SyncInventory, SyncReport,
};
use crate::repo::config::{GlobalConfig, RemoteSpec, RepoConfig};
use crate::repo::ignore::{IgnoreMatcher, DEFAULT_TALOSIGNORE};

pub const TALOS_DIR: &str = ".talos";
const HEAD_FILE: &str = "HEAD";
const MERGE_HEAD_FILE: &str = "MERGE_HEAD";
const CONFIG_FILE: &str = "config.toml";
const INDEX_FILE: &str = "index.sqlite";
const AUDIT_FILE: &str = "audit/ledger.sqlite";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddOptions {
    pub lazy: bool,
    pub force_raw_cdc: bool,
    pub codec_override: Option<MeshCodecConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddedFileReport {
    pub path: String,
    pub artifact_id: Hash,
    pub content_hash: Hash,
    pub size_bytes: u64,
    pub kind: ArtifactKind,
    pub encoding: String,
    pub hydration: Hydration,
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusReport {
    pub branch: Option<String>,
    pub head_snapshot: Option<Hash>,
    pub offline: bool,
    pub staged: Vec<StagingRow>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    pub untracked: Vec<String>,
    pub lazy_unhydrated: Vec<String>,
    pub locks: Vec<LockRecord>,
    pub conflicts: Vec<ConflictRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: Hash,
    pub parents: Vec<Hash>,
    pub tree_id: Hash,
    pub author: String,
    pub actor_type: ActorType,
    pub timestamp: String,
    pub message: String,
    pub gate_summary: GateSummary,
    pub derivation_count: usize,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub target: Hash,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDiffEntry {
    pub path: String,
    /// `"added"`, `"removed"`, or `"modified"`.
    pub status: String,
    pub kind: ArtifactKind,
    pub old_artifact_id: Option<Hash>,
    pub new_artifact_id: Option<Hash>,
    pub old_size_bytes: Option<u64>,
    pub new_size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param_diffs: Option<Vec<ParamDiffEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh_diff: Option<MeshGeomDiff>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoDiffReport {
    pub base_rev: String,
    pub head_rev: String,
    pub base_snapshot: Hash,
    pub head_snapshot: Hash,
    pub files: Vec<FileDiffEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeReport {
    /// `"already_up_to_date"`, `"fast_forward"`, `"merged"`, or `"conflict"`.
    pub status: String,
    pub snapshot_id: Option<Hash>,
    pub merged_paths: Vec<String>,
    pub conflicts: Vec<ConflictRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineageNode {
    pub derivation_id: Hash,
    pub stage: String,
    pub profile: String,
    pub solver: String,
    pub inputs: BTreeMap<String, Hash>,
    pub outputs: BTreeMap<String, Hash>,
    pub metrics: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineageReport {
    pub target: String,
    pub target_hash: Hash,
    pub upstream: Vec<LineageNode>,
    pub downstream: Vec<LineageNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcReport {
    pub dry_run: bool,
    pub live_snapshots: usize,
    pub live_objects: usize,
    pub live_chunks: usize,
    pub chunks_removed: usize,
    pub objects_removed: usize,
    pub layouts_removed: usize,
    pub snapshots_removed: usize,
    pub derivations_removed: usize,
    pub bytes_reclaimed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub content_hash: Hash,
    pub encoding: String,
    pub size_bytes: u64,
    pub ok: bool,
}

pub struct TalosRepo {
    root: PathBuf,
    talos_dir: PathBuf,
    chunks: FsChunkStore,
    objects: FsObjectStore,
    index: SqliteIndex,
    audit: AuditLedger,
    config: RepoConfig,
}

impl TalosRepo {
    /// Initialize a new standalone `.talos/` repository at `root`.
    pub fn init(root: impl AsRef<Path>, offline: bool) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        let talos_dir = root.join(TALOS_DIR);
        if talos_dir.exists() {
            return Err(TalosError::RepoAlreadyExists(root));
        }

        fs::create_dir_all(talos_dir.join("store/chunks"))?;
        fs::create_dir_all(talos_dir.join("store/objects"))?;
        fs::create_dir_all(talos_dir.join("audit"))?;

        let mut config = RepoConfig::default();
        config.repo.offline = offline;
        config.save(&talos_dir.join(CONFIG_FILE))?;
        atomic_write(&talos_dir.join(HEAD_FILE), b"ref: refs/heads/main\n")?;

        let talosignore_path = root.join(".talosignore");
        if !talosignore_path.exists() {
            atomic_write(&talosignore_path, DEFAULT_TALOSIGNORE.as_bytes())?;
        }

        let mut chunks = FsChunkStore::new(talos_dir.join("store/chunks"))?;
        chunks.gpu = config.gpu_preference();
        let objects = FsObjectStore::new(talos_dir.join("store/objects"))?;
        let index = SqliteIndex::open(&talos_dir.join(INDEX_FILE))?;
        let audit = AuditLedger::open(&talos_dir.join(AUDIT_FILE))?;

        Ok(Self {
            root,
            talos_dir,
            chunks,
            objects,
            index,
            audit,
            config,
        })
    }

    /// Open an existing repository at `start_path` or any ancestor directory.
    pub fn open(start_path: impl AsRef<Path>) -> Result<Self> {
        let mut cur = start_path
            .as_ref()
            .canonicalize()
            .unwrap_or_else(|_| start_path.as_ref().to_path_buf());
        if cur.is_file() {
            cur = cur.parent().map(Path::to_path_buf).unwrap_or(cur);
        }
        loop {
            let candidate = cur.join(TALOS_DIR);
            if candidate.is_dir() {
                let mut chunks = FsChunkStore::new(candidate.join("store/chunks"))?;
                let objects = FsObjectStore::new(candidate.join("store/objects"))?;
                let index = SqliteIndex::open(&candidate.join(INDEX_FILE))?;
                let audit = AuditLedger::open(&candidate.join(AUDIT_FILE))?;
                let config = RepoConfig::load(&candidate.join(CONFIG_FILE))?;
                chunks.gpu = config.gpu_preference();
                return Ok(Self {
                    root: cur,
                    talos_dir: candidate,
                    chunks,
                    objects,
                    index,
                    audit,
                    config,
                });
            }
            if !cur.pop() {
                return Err(TalosError::RepoNotFound(start_path.as_ref().to_path_buf()));
            }
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn talos_dir(&self) -> &Path {
        &self.talos_dir
    }

    pub fn config(&self) -> &RepoConfig {
        &self.config
    }

    pub fn chunks(&self) -> &FsChunkStore {
        &self.chunks
    }

    pub fn objects(&self) -> &FsObjectStore {
        &self.objects
    }

    pub fn index(&self) -> &SqliteIndex {
        &self.index
    }

    pub fn audit_usage(&self) -> Result<BTreeMap<String, f64>> {
        self.audit.usage_by_actor()
    }

    // ---- HEAD & Ref resolution ----

    /// Return `(optional_branch_name, optional_target_snapshot_id)`.
    pub fn read_head(&self) -> Result<(Option<String>, Option<Hash>)> {
        let raw = fs::read_to_string(self.talos_dir.join(HEAD_FILE))?;
        let trimmed = raw.trim();
        if let Some(ref_name) = trimmed.strip_prefix("ref:") {
            let ref_name = ref_name.trim();
            let branch = ref_name.strip_prefix("refs/heads/").map(str::to_string);
            let target = self.index.get_ref(ref_name)?;
            Ok((branch, target))
        } else if trimmed.is_empty() {
            Ok((None, None))
        } else {
            Ok((None, Some(Hash::from_hex(trimmed)?)))
        }
    }

    fn current_head_ref_name(&self) -> Result<Option<String>> {
        let raw = fs::read_to_string(self.talos_dir.join(HEAD_FILE))?;
        let trimmed = raw.trim();
        Ok(trimmed.strip_prefix("ref:").map(|s| s.trim().to_string()))
    }

    pub fn resolve_rev(&self, rev: &str) -> Result<Hash> {
        if rev == "HEAD" {
            return self
                .read_head()?
                .1
                .ok_or_else(|| TalosError::RefNotFound("HEAD has no commits yet".into()));
        }
        // Branch name
        if let Some(h) = self.index.get_ref(&format!("refs/heads/{rev}"))? {
            return Ok(h);
        }
        // Tag name
        if let Some(h) = self.index.get_ref(&format!("refs/tags/{rev}"))? {
            return Ok(h);
        }
        // Remote-tracking ref (e.g. origin/main)
        if let Some(h) = self.index.get_ref(&format!("refs/remotes/{rev}"))? {
            return Ok(h);
        }
        // Full ref name
        if let Some(h) = self.index.get_ref(rev)? {
            return Ok(h);
        }
        // Full 64-char hash
        if rev.len() == 64 {
            if let Ok(h) = Hash::from_hex(rev) {
                if self.objects.exists(&h) {
                    return Ok(h);
                }
            }
        }
        // Short snapshot hash prefix
        if rev.len() >= 4 && rev.chars().all(|c| c.is_ascii_hexdigit()) {
            let matches = self
                .index
                .resolve_snapshot_prefix(&rev.to_ascii_lowercase())?;
            if matches.len() == 1 {
                return Ok(matches[0]);
            } else if matches.len() > 1 {
                return Err(TalosError::InvalidOperation(format!(
                    "ambiguous snapshot prefix '{rev}' ({} matches)",
                    matches.len()
                )));
            }
        }
        Err(TalosError::RefNotFound(rev.to_string()))
    }

    fn head_tree(&self) -> Result<Option<Tree>> {
        match self.read_head()?.1 {
            Some(snap_id) => {
                let snap: Snapshot = self.objects.get(&snap_id)?;
                let tree: Tree = self.objects.get(&snap.tree_id)?;
                Ok(Some(tree))
            }
            None => Ok(None),
        }
    }

    // ---- Path helpers ----

    pub fn normalize_rel_path(&self, raw: &str) -> Result<String> {
        let p = Path::new(raw);
        let rel = if p.is_absolute() {
            p.strip_prefix(&self.root).map_err(|_| {
                TalosError::InvalidOperation(format!(
                    "path '{}' is outside repository root",
                    p.display()
                ))
            })?
        } else {
            p
        };

        let mut parts: Vec<String> = Vec::new();
        for comp in rel.components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(os) => parts.push(os.to_string_lossy().to_string()),
                Component::ParentDir => {
                    if parts.pop().is_none() {
                        return Err(TalosError::InvalidOperation(format!(
                            "path '{raw}' escapes repository root"
                        )));
                    }
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(TalosError::InvalidOperation(format!(
                        "invalid relative path '{raw}'"
                    )));
                }
            }
        }
        if parts.is_empty() {
            return Err(TalosError::InvalidOperation("empty path".into()));
        }
        Ok(parts.join("/"))
    }

    fn abs_path(&self, rel_posix: &str) -> PathBuf {
        let mut p = self.root.clone();
        for seg in rel_posix.split('/') {
            p.push(seg);
        }
        p
    }

    // ---- Ingest & Staging (`talos add`) ----

    /// Chunk, classify, optionally encode meshes, store, and stage paths.
    pub fn add(&self, raw_paths: &[String], opts: &AddOptions) -> Result<Vec<AddedFileReport>> {
        let ignore = IgnoreMatcher::load(&self.root)?;
        let (branch_opt, _) = self.read_head()?;
        let cur_branch = branch_opt.unwrap_or_else(|| "detached".to_string());

        let head_tree_entries: BTreeMap<String, TreeEntry> = self
            .head_tree()?
            .map(|t| t.entries.into_iter().map(|e| (e.path.clone(), e)).collect())
            .unwrap_or_default();

        // Expand directories and "." cleanly
        let mut targets: BTreeSet<String> = BTreeSet::new();
        for raw in raw_paths {
            let trimmed = raw.trim();
            if trimmed == "." || trimmed == "./" || trimmed.is_empty() {
                for rel in self.walk_workspace(&ignore)? {
                    targets.insert(rel);
                }
                // Also stage deletions of tracked files removed from disk
                for tracked in head_tree_entries.keys() {
                    if !self.abs_path(tracked).exists() {
                        let is_lazy_unhydrated = self
                            .index
                            .get_working_stat(tracked)?
                            .map(|ws| !ws.hydrated)
                            .unwrap_or(false);
                        if !is_lazy_unhydrated {
                            targets.insert(tracked.clone());
                        }
                    }
                }
                continue;
            }
            let rel = self.normalize_rel_path(trimmed)?;
            let abs = self.abs_path(&rel);
            if abs.is_dir() {
                for entry in walkdir::WalkDir::new(&abs) {
                    let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
                    if entry.file_type().is_file() {
                        let r = self.normalize_rel_path(&entry.path().to_string_lossy())?;
                        if !ignore.is_ignored(&r) {
                            targets.insert(r);
                        }
                    }
                }
            } else {
                targets.insert(rel);
            }
        }

        let mut mesh_layouts =
            self.prepare_polymesh_layouts(&targets, &ignore, &head_tree_entries, &cur_branch, opts);
        let mut reports = Vec::new();
        for rel in targets {
            if ignore.is_ignored(&rel) {
                continue;
            }
            // Enforce active CAD/binary lock ownership!
            if let Some(lock) = self.index.get_lock(&rel)? {
                if lock.branch != cur_branch || !self.owns_lock(&lock.owner) {
                    return Err(TalosError::PathLocked {
                        path: rel,
                        owner: lock.owner,
                        branch: lock.branch,
                    });
                }
            }

            let abs = self.abs_path(&rel);
            if !abs.exists() {
                // Stage deletion if tracked in HEAD
                if head_tree_entries.contains_key(&rel) {
                    self.index.upsert_staging(&StagingRow {
                        path: rel.clone(),
                        artifact_id: None,
                        hydration: Hydration::Eager,
                        op: "delete".to_string(),
                    })?;
                    self.index.delete_working_stat(&rel)?;
                    continue;
                } else {
                    return Err(TalosError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("path not found: {rel}"),
                    )));
                }
            }

            let layout = mesh_layouts.remove(&rel);
            if let Some(rep) =
                self.ingest_and_stage_file(&rel, &abs, &head_tree_entries, opts, layout)?
            {
                reports.push(rep);
            }
        }

        Ok(reports)
    }

    fn ingest_and_stage_file(
        &self,
        rel_path: &str,
        abs_path: &Path,
        head_entries: &BTreeMap<String, TreeEntry>,
        opts: &AddOptions,
        prepared_layout: Option<Layout>,
    ) -> Result<Option<AddedFileReport>> {
        let meta = fs::metadata(abs_path)?;
        let size_bytes = meta.len();
        let mtime_ns = file_mtime_ns(&meta);

        let existing_head = head_entries.get(rel_path);
        let hydration = if opts.lazy || size_bytes >= self.config.repo.lazy_threshold_bytes {
            Hydration::Lazy
        } else if let Some(he) = existing_head {
            he.hydration
        } else {
            Hydration::Eager
        };

        // Fast-path: if unchanged on disk (matching working_stat + HEAD) and no re-encoding override, skip!
        if !opts.force_raw_cdc && opts.codec_override.is_none() && prepared_layout.is_none() {
            if let (Some(he), Some(ws)) = (existing_head, self.index.get_working_stat(rel_path)?) {
                if he.hydration == hydration
                    && matches_working_stat(&ws, he.artifact_id, abs_path, &meta)?
                {
                    self.index.delete_staging(rel_path)?;
                    return Ok(None);
                }
            }
        }

        // Zero-copy mmap for non-empty files (MESH_CODEC_PLAN.md §9.1)
        let _mmap_holder: Option<Mmap>;
        let empty_slice: &[u8] = &[];
        let bytes: &[u8] = if size_bytes == 0 {
            _mmap_holder = None;
            empty_slice
        } else {
            let f = File::open(abs_path)?;
            // SAFETY: file is opened read-only for the duration of ingest; single-process CLI.
            let mmap = unsafe { Mmap::map(&f)? };
            _mmap_holder = Some(mmap);
            _mmap_holder.as_ref().unwrap().as_ref()
        };

        let mut codec_cfg = opts
            .codec_override
            .clone()
            .unwrap_or_else(|| self.config.mesh_codec_config());
        if opts.force_raw_cdc {
            codec_cfg.enabled = false;
        }

        let (artifact_id, artifact, encoding, fallback_reason) = match prepared_layout {
            Some(layout)
                if layout.size_bytes == bytes.len() as u64
                    && layout.content_hash == Hash::of_bytes(bytes) =>
            {
                self.store_ingested_layout(
                    ArtifactKind::classify(rel_path, bytes),
                    layout,
                    None,
                    None,
                )?
            }
            _ => self.ingest_bytes_with_config(rel_path, bytes, &codec_cfg)?,
        };

        self.index.upsert_working_stat(&WorkingStatRow {
            path: rel_path.to_string(),
            mtime_ns,
            size_bytes,
            artifact_id,
            content_hash: artifact.content_hash,
            hydrated: true,
        })?;

        // If identical to HEAD (and same hydration), do not create a no-op staging entry
        if let Some(he) = existing_head {
            if he.artifact_id == artifact_id && he.hydration == hydration {
                self.index.delete_staging(rel_path)?;
                return Ok(None);
            }
        }

        let op = if existing_head.is_some() {
            "modify"
        } else {
            "add"
        };

        self.index.upsert_staging(&StagingRow {
            path: rel_path.to_string(),
            artifact_id: Some(artifact_id),
            hydration,
            op: op.to_string(),
        })?;

        Ok(Some(AddedFileReport {
            path: rel_path.to_string(),
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes,
            kind: artifact.kind,
            encoding,
            hydration,
            fallback_reason,
        }))
    }

    /// Ingest raw bytes directly into CAS + Artifact objects without writing to the workspace.
    pub fn ingest_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<AddedFileReport> {
        let codec_cfg = self.config.mesh_codec_config();
        let (artifact_id, artifact, encoding, fallback_reason) =
            self.ingest_bytes_with_config(rel_path, bytes, &codec_cfg)?;
        Ok(AddedFileReport {
            path: rel_path.to_string(),
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes: artifact.size_bytes,
            kind: artifact.kind,
            encoding,
            hydration: Hydration::Eager,
            fallback_reason,
        })
    }

    /// Ingest raw bytes into CAS + Layout + Artifact objects (atomic crash-safe ordering!).
    pub fn ingest_bytes_with_config(
        &self,
        rel_path: &str,
        bytes: &[u8],
        codec_cfg: &MeshCodecConfig,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        let kind = ArtifactKind::classify(rel_path, bytes);
        let outcome = encode_file(rel_path, kind, bytes, codec_cfg, &self.chunks)?;
        let fallback = outcome
            .fallback_reason
            .map(|reason| reason.as_str().to_string());
        self.store_ingested_layout(kind, outcome.layout, outcome.semantic_meta, fallback)
    }

    fn store_ingested_layout(
        &self,
        kind: ArtifactKind,
        layout: Layout,
        semantic_meta: Option<MeshSemanticMeta>,
        fallback_reason: Option<String>,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        // Write Layout object first, then record layouts SQLite row LAST (crash-safe §9.1 step 13).
        let layout_id = self.objects.put(&layout)?;
        let encoding = layout.encoding_name().to_string();
        self.index.upsert_layout(
            &layout.content_hash,
            &encoding,
            &layout_id,
            fallback_reason.as_deref(),
        )?;

        let artifact = Artifact::new(
            kind,
            layout.size_bytes,
            layout.content_hash,
            semantic_meta.map(serde_json::to_value).transpose()?,
        );
        let artifact_id = self.objects.put(&artifact)?;
        Ok((artifact_id, artifact, encoding, fallback_reason))
    }

    // ---- Status (Fast mtime/size path!) ----

    pub fn status(&self) -> Result<StatusReport> {
        let ignore = IgnoreMatcher::load(&self.root)?;
        let (branch, head_snapshot) = self.read_head()?;
        let staged = self.index.list_staging()?;
        let locks = self.index.list_locks()?;
        let conflicts = self.index.list_conflicts()?;

        let staged_map: HashMap<String, StagingRow> = staged
            .iter()
            .cloned()
            .map(|r| (r.path.clone(), r))
            .collect();
        let working_stats: HashMap<String, WorkingStatRow> = self
            .index
            .list_working_stats()?
            .into_iter()
            .map(|r| (r.path.clone(), r))
            .collect();
        let head_map: BTreeMap<String, TreeEntry> = self
            .head_tree()?
            .map(|t| t.entries.into_iter().map(|e| (e.path.clone(), e)).collect())
            .unwrap_or_default();

        // Effective baseline for comparing working tree = HEAD overlaid with staging
        let mut expected_map: BTreeMap<String, (Hash, Hydration)> = BTreeMap::new();
        for (p, e) in &head_map {
            expected_map.insert(p.clone(), (e.artifact_id, e.hydration));
        }
        for (p, s) in &staged_map {
            if s.op == "delete" {
                expected_map.remove(p);
            } else if let Some(aid) = s.artifact_id {
                expected_map.insert(p.clone(), (aid, s.hydration));
            }
        }

        let workspace_files: BTreeSet<String> = self.walk_workspace(&ignore)?.into_iter().collect();

        let mut modified = Vec::new();
        let mut deleted = Vec::new();
        let mut untracked = Vec::new();
        let mut lazy_unhydrated = Vec::new();

        for (path, (exp_aid, _)) in &expected_map {
            let abs = self.abs_path(path);
            if !abs.exists() {
                let is_lazy = working_stats
                    .get(path)
                    .map(|ws| !ws.hydrated)
                    .unwrap_or(false);
                if is_lazy {
                    lazy_unhydrated.push(path.clone());
                } else {
                    deleted.push(path.clone());
                }
                continue;
            }
            let meta = fs::metadata(&abs)?;
            let mtime = file_mtime_ns(&meta);
            let size = meta.len();

            // Fast-path stat check: avoids re-hashing unchanged multi-GB files!
            if let Some(ws) = working_stats.get(path) {
                if matches_working_stat(ws, *exp_aid, &abs, &meta)? {
                    continue;
                }
            }
            // Slow-path verify content hash
            let art: Artifact = self.objects.get(exp_aid)?;
            let cur_hash = hash_file(&abs)?;
            if cur_hash != art.content_hash {
                modified.push(path.clone());
            } else {
                // Refresh working_stat cache so future `status` calls hit fast-path
                self.index.upsert_working_stat(&WorkingStatRow {
                    path: path.clone(),
                    mtime_ns: mtime,
                    size_bytes: size,
                    artifact_id: *exp_aid,
                    content_hash: cur_hash,
                    hydrated: true,
                })?;
            }
        }

        for path in workspace_files {
            if !expected_map.contains_key(&path) && !staged_map.contains_key(&path) {
                untracked.push(path);
            }
        }

        Ok(StatusReport {
            branch,
            head_snapshot,
            offline: self.config.repo.offline,
            staged,
            modified,
            deleted,
            untracked,
            lazy_unhydrated,
            locks,
            conflicts,
        })
    }

    // ---- Commit (`talos commit`) ----

    pub fn commit(
        &self,
        message: &str,
        author: Option<&str>,
        actor_type: ActorType,
        derivations: Vec<Hash>,
        gate_summary: Option<GateSummary>,
        tags: Vec<String>,
    ) -> Result<Hash> {
        let conflicts = self.index.list_conflicts()?;
        if !conflicts.is_empty() {
            let paths: Vec<_> = conflicts.into_iter().map(|c| c.path).collect();
            return Err(TalosError::MergeConflict(paths.join(", ")));
        }

        let staged = self.index.list_staging()?;
        let merge_head_path = self.talos_dir.join(MERGE_HEAD_FILE);
        let merge_parent = if merge_head_path.exists() {
            let s = fs::read_to_string(&merge_head_path)?;
            Some(Hash::from_hex(s.trim())?)
        } else {
            None
        };

        if staged.is_empty() && derivations.is_empty() && merge_parent.is_none() {
            return Err(TalosError::InvalidOperation(
                "nothing staged to commit (run `talos add <paths>` first)".into(),
            ));
        }

        let (_, head_snap_opt) = self.read_head()?;
        let mut entries: BTreeMap<String, TreeEntry> = self
            .head_tree()?
            .map(|t| t.entries.into_iter().map(|e| (e.path.clone(), e)).collect())
            .unwrap_or_default();

        for row in &staged {
            if row.op == "delete" {
                entries.remove(&row.path);
            } else if let Some(aid) = row.artifact_id {
                entries.insert(
                    row.path.clone(),
                    TreeEntry {
                        path: row.path.clone(),
                        artifact_id: aid,
                        mode: "0644".to_string(),
                        hydration: row.hydration,
                    },
                );
            }
        }

        let tree = Tree::new(entries.into_values().collect());
        let tree_id = self.objects.put(&tree)?;

        let mut parents = Vec::new();
        if let Some(p) = head_snap_opt {
            parents.push(p);
        }
        if let Some(mp) = merge_parent {
            if !parents.contains(&mp) {
                parents.push(mp);
            }
        }

        let snap = Snapshot {
            obj_type: "snapshot".to_string(),
            parents,
            tree_id,
            derivations,
            gate_summary: gate_summary.unwrap_or_default(),
            author: author
                .map(str::to_string)
                .unwrap_or_else(|| self.effective_author()),
            actor_type,
            timestamp: Utc::now().to_rfc3339(),
            message: message.to_string(),
            tags: tags.clone(),
        };
        let snap_id = self.objects.put(&snap)?;
        self.index.insert_snapshot(&snap_id, &snap)?;

        // Append immutable hash-chained snapshot receipt to `.talos/audit/ledger.sqlite`
        let gate_json = serde_json::to_string(&snap.gate_summary).unwrap_or_else(|_| "{}".into());
        let _ = self.audit.append(&NewAuditEvent {
            event_kind: "snapshot".into(),
            actor_type: snap.actor_type.as_str().into(),
            actor_id: snap.author.clone(),
            snapshot_id: snap_id.to_hex(),
            derivation_id: String::new(),
            derivation_key: String::new(),
            stage: "commit".into(),
            solver_digest: String::new(),
            atr_units: 0.0,
            cpu_core_hours: 0.0,
            wall_seconds: 0.0,
            mesh_cells: 0,
            compute_json: serde_json::json!({
                "derivations_attached": snap.derivations.len(),
                "message": snap.message,
            })
            .to_string(),
            gate_json,
        })?;

        // Update HEAD branch ref or detached HEAD
        if let Some(ref_name) = self.current_head_ref_name()? {
            self.index.set_ref(&ref_name, &snap_id)?;
        } else {
            atomic_write(
                &self.talos_dir.join(HEAD_FILE),
                format!("{snap_id}\n").as_bytes(),
            )?;
        }
        for tag in &tags {
            self.index.set_ref(&format!("refs/tags/{tag}"), &snap_id)?;
        }

        self.index.clear_staging()?;
        if merge_head_path.exists() {
            fs::remove_file(&merge_head_path)?;
        }

        Ok(snap_id)
    }

    // ---- Log (`talos log`) ----

    pub fn log(&self, rev: Option<&str>, limit: usize) -> Result<Vec<LogEntry>> {
        let start = match rev {
            Some(r) => self.resolve_rev(r)?,
            None => match self.read_head()?.1 {
                Some(h) => h,
                None => return Ok(Vec::new()),
            },
        };

        let mut visited: HashSet<Hash> = HashSet::new();
        let mut queue: VecDeque<Hash> = VecDeque::new();
        queue.push_back(start);
        visited.insert(start);

        let mut entries = Vec::new();
        while let Some(id) = queue.pop_front() {
            let snap: Snapshot = self.objects.get(&id)?;
            for &p in &snap.parents {
                if visited.insert(p) {
                    queue.push_back(p);
                }
            }
            entries.push(LogEntry {
                id,
                parents: snap.parents,
                tree_id: snap.tree_id,
                author: snap.author,
                actor_type: snap.actor_type,
                timestamp: snap.timestamp,
                message: snap.message,
                gate_summary: snap.gate_summary,
                derivation_count: snap.derivations.len(),
                tags: snap.tags,
            });
            if limit > 0 && entries.len() >= limit {
                break;
            }
        }
        entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(entries)
    }

    // ---- Branching (`talos branch`) ----

    pub fn branch_list(&self) -> Result<Vec<BranchInfo>> {
        let (cur_branch, _) = self.read_head()?;
        let refs = self.index.list_refs(Some("refs/heads/"))?;
        Ok(refs
            .into_iter()
            .filter_map(|r| {
                let name = r.name.strip_prefix("refs/heads/")?.to_string();
                let is_current = cur_branch.as_deref() == Some(name.as_str());
                Some(BranchInfo {
                    name,
                    target: r.target_snapshot_id,
                    is_current,
                })
            })
            .collect())
    }

    pub fn branch_create(&self, name: &str, start_rev: Option<&str>) -> Result<Hash> {
        let ref_name = format!("refs/heads/{name}");
        if self.index.get_ref(&ref_name)?.is_some() {
            return Err(TalosError::RefAlreadyExists(name.to_string()));
        }
        let target = match start_rev {
            Some(r) => self.resolve_rev(r)?,
            None => self.resolve_rev("HEAD")?,
        };
        self.index.set_ref(&ref_name, &target)?;
        Ok(target)
    }

    pub fn branch_delete(&self, name: &str) -> Result<()> {
        let (cur_branch, _) = self.read_head()?;
        if cur_branch.as_deref() == Some(name) {
            return Err(TalosError::InvalidOperation(format!(
                "cannot delete currently checked out branch '{name}'"
            )));
        }
        let deleted = self.index.delete_ref(&format!("refs/heads/{name}"))?;
        if !deleted {
            return Err(TalosError::RefNotFound(name.to_string()));
        }
        Ok(())
    }

    // ---- Checkout & Lazy Hydration (`talos checkout`, `talos hydrate`) ----

    pub fn checkout(&self, target_ref: &str, lazy: bool, force: bool) -> Result<Hash> {
        if !force {
            let st = self.status()?;
            if !st.conflicts.is_empty() {
                return Err(TalosError::MergeConflict(
                    "resolve conflicts before checkout".into(),
                ));
            }
            if !st.staged.is_empty() || !st.modified.is_empty() || !st.deleted.is_empty() {
                return Err(TalosError::InvalidOperation(
                    "working tree has uncommitted changes (commit or pass --force)".into(),
                ));
            }
        }

        let is_branch = self
            .index
            .get_ref(&format!("refs/heads/{target_ref}"))?
            .is_some();
        let target_snap_id = self.resolve_rev(target_ref)?;
        let target_snap: Snapshot = self.objects.get(&target_snap_id)?;
        let target_tree: Tree = self.objects.get(&target_snap.tree_id)?;

        // Remove files tracked in old HEAD that are absent in target tree
        let target_paths: HashSet<&str> = target_tree
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .collect();
        if let Some(old_tree) = self.head_tree()? {
            for e in &old_tree.entries {
                if !target_paths.contains(e.path.as_str()) {
                    let abs = self.abs_path(&e.path);
                    if abs.exists() {
                        fs::remove_file(&abs)?;
                        prune_empty_parents(&abs, &self.root);
                    }
                }
            }
        }

        self.index.clear_working_stat()?;
        self.index.clear_staging()?;
        self.index.clear_conflicts()?;

        // Materialize entries (skipping lazy files if `lazy == true`)
        let mut polymesh = PolyMeshDecoder::default();
        for entry in &target_tree.entries {
            let art: Artifact = self.objects.get(&entry.artifact_id)?;
            let abs = self.abs_path(&entry.path);

            if lazy && entry.hydration == Hydration::Lazy {
                if abs.exists() {
                    fs::remove_file(&abs)?;
                    prune_empty_parents(&abs, &self.root);
                }
                self.index.upsert_working_stat(&WorkingStatRow {
                    path: entry.path.clone(),
                    mtime_ns: 0,
                    size_bytes: art.size_bytes,
                    artifact_id: entry.artifact_id,
                    content_hash: art.content_hash,
                    hydrated: false,
                })?;
                continue;
            }

            // Skip rewrite if already present on disk with exact content_hash!
            let already_matches = abs.exists()
                && fs::metadata(&abs)
                    .map(|m| m.len() == art.size_bytes)
                    .unwrap_or(false)
                && hash_file(&abs)
                    .map(|h| h == art.content_hash)
                    .unwrap_or(false);

            if !already_matches {
                let layout = self.load_layout(&art.content_hash)?;
                decode_layout_to_file_with_cache(&layout, &self.chunks, &abs, &mut polymesh)?;
            }

            let meta = fs::metadata(&abs)?;
            self.index.upsert_working_stat(&WorkingStatRow {
                path: entry.path.clone(),
                mtime_ns: file_mtime_ns(&meta),
                size_bytes: meta.len(),
                artifact_id: entry.artifact_id,
                content_hash: art.content_hash,
                hydrated: true,
            })?;
        }

        if is_branch {
            atomic_write(
                &self.talos_dir.join(HEAD_FILE),
                format!("ref: refs/heads/{target_ref}\n").as_bytes(),
            )?;
        } else {
            atomic_write(
                &self.talos_dir.join(HEAD_FILE),
                format!("{target_snap_id}\n").as_bytes(),
            )?;
        }

        Ok(target_snap_id)
    }

    /// Materialize lazy unhydrated paths on demand from current HEAD.
    pub fn hydrate(&self, raw_paths: &[String]) -> Result<Vec<String>> {
        let Some(tree) = self.head_tree()? else {
            return Ok(Vec::new());
        };
        let entry_map = tree.entry_map();

        let target_paths: Vec<String> = if raw_paths.is_empty() {
            self.index
                .list_working_stats()?
                .into_iter()
                .filter(|w| !w.hydrated)
                .map(|w| w.path)
                .collect()
        } else {
            raw_paths
                .iter()
                .map(|p| self.normalize_rel_path(p))
                .collect::<Result<Vec<_>>>()?
        };

        let mut hydrated = Vec::new();
        let mut polymesh = PolyMeshDecoder::default();
        let local_remotes: Vec<_> = self
            .live_config()
            .remotes
            .values()
            .filter(|spec| !is_network_url(&spec.url))
            .map(|spec| LocalFsRemote::open(strip_file_url(&spec.url)))
            .collect();
        for rel in target_paths {
            let entry = entry_map.get(rel.as_str()).ok_or_else(|| {
                TalosError::InvalidOperation(format!("path '{rel}' is not tracked in HEAD"))
            })?;
            let art: Artifact = self.objects.get(&entry.artifact_id)?;
            let layout = self.load_layout(&art.content_hash)?;
            let abs = self.abs_path(&rel);
            // A local lazy pull can defer both raw base and patch chunks.
            for hash in layout.referenced_chunks() {
                if self.chunks.exists(&hash) {
                    continue;
                }
                let key = chunk_key(&hash);
                for remote in &local_remotes {
                    if remote.exists(&key)? {
                        self.chunks.put_framed_verified(&hash, &remote.get(&key)?)?;
                        break;
                    }
                }
            }
            decode_layout_to_file_with_cache(&layout, &self.chunks, &abs, &mut polymesh)?;

            let meta = fs::metadata(&abs)?;
            self.index.upsert_working_stat(&WorkingStatRow {
                path: rel.clone(),
                mtime_ns: file_mtime_ns(&meta),
                size_bytes: meta.len(),
                artifact_id: entry.artifact_id,
                content_hash: art.content_hash,
                hydrated: true,
            })?;
            hydrated.push(rel);
        }
        Ok(hydrated)
    }

    // ---- Typed Diff (`talos diff <revA> <revB>`) ----

    pub fn diff(
        &self,
        base_rev: &str,
        head_rev: &str,
        include_heatmap: bool,
    ) -> Result<RepoDiffReport> {
        let base_snap_id = self.resolve_rev(base_rev)?;
        let head_snap_id = self.resolve_rev(head_rev)?;
        let base_snap: Snapshot = self.objects.get(&base_snap_id)?;
        let head_snap: Snapshot = self.objects.get(&head_snap_id)?;
        let base_tree: Tree = self.objects.get(&base_snap.tree_id)?;
        let head_tree: Tree = self.objects.get(&head_snap.tree_id)?;

        let map_a = base_tree.entry_map();
        let map_b = head_tree.entry_map();
        let mut all_paths: BTreeSet<&str> = BTreeSet::new();
        all_paths.extend(map_a.keys().copied());
        all_paths.extend(map_b.keys().copied());

        let mut files = Vec::new();
        for path in all_paths {
            match (map_a.get(path), map_b.get(path)) {
                (Some(ea), Some(eb)) if ea.artifact_id == eb.artifact_id => continue,
                (Some(ea), Some(eb)) => {
                    let art_a: Artifact = self.objects.get(&ea.artifact_id)?;
                    let art_b: Artifact = self.objects.get(&eb.artifact_id)?;
                    let layout_a = self.load_layout(&art_a.content_hash)?;
                    let layout_b = self.load_layout(&art_b.content_hash)?;

                    let mut param_diffs = None;
                    let mut mesh_diff = None;

                    if art_b.kind == ArtifactKind::CadStl && art_a.kind == ArtifactKind::CadStl {
                        let meta_a: Option<MeshSemanticMeta> = art_a
                            .semantic_meta
                            .clone()
                            .and_then(|v| serde_json::from_value(v).ok());
                        let meta_b: Option<MeshSemanticMeta> = art_b
                            .semantic_meta
                            .clone()
                            .and_then(|v| serde_json::from_value(v).ok());
                        if let Ok(gd) = diff_stl_layouts(
                            &layout_a,
                            &layout_b,
                            meta_a.as_ref(),
                            meta_b.as_ref(),
                            &self.chunks,
                            include_heatmap,
                        ) {
                            mesh_diff = Some(gd);
                        }
                    } else if art_b.kind.is_structured_config()
                        || path.ends_with(".yaml")
                        || path.ends_with(".yml")
                        || path.ends_with(".json")
                    {
                        if let (Ok(ba), Ok(bb)) = (
                            decode_layout(&layout_a, &self.chunks),
                            decode_layout(&layout_b, &self.chunks),
                        ) {
                            if let (Ok(va), Ok(vb)) =
                                (parse_structured_bytes(&ba), parse_structured_bytes(&bb))
                            {
                                param_diffs = Some(diff_structured_values(&va, &vb));
                            }
                        }
                    }

                    files.push(FileDiffEntry {
                        path: path.to_string(),
                        status: "modified".to_string(),
                        kind: art_b.kind,
                        old_artifact_id: Some(ea.artifact_id),
                        new_artifact_id: Some(eb.artifact_id),
                        old_size_bytes: Some(art_a.size_bytes),
                        new_size_bytes: Some(art_b.size_bytes),
                        param_diffs,
                        mesh_diff,
                    });
                }
                (None, Some(eb)) => {
                    let art_b: Artifact = self.objects.get(&eb.artifact_id)?;
                    files.push(FileDiffEntry {
                        path: path.to_string(),
                        status: "added".to_string(),
                        kind: art_b.kind,
                        old_artifact_id: None,
                        new_artifact_id: Some(eb.artifact_id),
                        old_size_bytes: None,
                        new_size_bytes: Some(art_b.size_bytes),
                        param_diffs: None,
                        mesh_diff: None,
                    });
                }
                (Some(ea), None) => {
                    let art_a: Artifact = self.objects.get(&ea.artifact_id)?;
                    files.push(FileDiffEntry {
                        path: path.to_string(),
                        status: "removed".to_string(),
                        kind: art_a.kind,
                        old_artifact_id: Some(ea.artifact_id),
                        new_artifact_id: None,
                        old_size_bytes: Some(art_a.size_bytes),
                        new_size_bytes: None,
                        param_diffs: None,
                        mesh_diff: None,
                    });
                }
                (None, None) => {}
            }
        }

        Ok(RepoDiffReport {
            base_rev: base_rev.to_string(),
            head_rev: head_rev.to_string(),
            base_snapshot: base_snap_id,
            head_snapshot: head_snap_id,
            files,
        })
    }

    // ---- Structured Merge & Binary Conflict Resolution (`talos merge`, `talos resolve`) ----

    pub fn merge(&self, branch_or_rev: &str, author: Option<&str>) -> Result<MergeReport> {
        let st = self.status()?;
        if !st.conflicts.is_empty() {
            return Err(TalosError::MergeConflict(
                "existing unresolved merge conflicts".into(),
            ));
        }
        if !st.staged.is_empty() || !st.modified.is_empty() || !st.deleted.is_empty() {
            return Err(TalosError::InvalidOperation(
                "commit or clean working tree before merging".into(),
            ));
        }

        let ours_id = self.resolve_rev("HEAD")?;
        let theirs_id = self.resolve_rev(branch_or_rev)?;

        if ours_id == theirs_id {
            return Ok(MergeReport {
                status: "already_up_to_date".to_string(),
                snapshot_id: Some(ours_id),
                merged_paths: Vec::new(),
                conflicts: Vec::new(),
            });
        }

        let lca = self.find_lca(ours_id, theirs_id)?;
        if lca == Some(theirs_id) {
            return Ok(MergeReport {
                status: "already_up_to_date".to_string(),
                snapshot_id: Some(ours_id),
                merged_paths: Vec::new(),
                conflicts: Vec::new(),
            });
        }

        // Fast-forward merge
        if lca == Some(ours_id) {
            if let Some(ref_name) = self.current_head_ref_name()? {
                self.index.set_ref(&ref_name, &theirs_id)?;
                let branch = ref_name
                    .strip_prefix("refs/heads/")
                    .unwrap_or(&ref_name)
                    .to_string();
                self.checkout(&branch, false, true)?;
            } else {
                self.checkout(&theirs_id.to_hex(), false, true)?;
            }
            return Ok(MergeReport {
                status: "fast_forward".to_string(),
                snapshot_id: Some(theirs_id),
                merged_paths: Vec::new(),
                conflicts: Vec::new(),
            });
        }

        let base_tree: Tree = match lca {
            Some(bid) => {
                let bsnap: Snapshot = self.objects.get(&bid)?;
                self.objects.get(&bsnap.tree_id)?
            }
            None => Tree::new(Vec::new()),
        };
        let ours_snap: Snapshot = self.objects.get(&ours_id)?;
        let theirs_snap: Snapshot = self.objects.get(&theirs_id)?;
        let ours_tree: Tree = self.objects.get(&ours_snap.tree_id)?;
        let theirs_tree: Tree = self.objects.get(&theirs_snap.tree_id)?;

        let bmap = base_tree.entry_map();
        let omap = ours_tree.entry_map();
        let tmap = theirs_tree.entry_map();

        let mut all_paths: BTreeSet<&str> = BTreeSet::new();
        all_paths.extend(bmap.keys().copied());
        all_paths.extend(omap.keys().copied());
        all_paths.extend(tmap.keys().copied());

        let mut merged_paths = Vec::new();
        let mut conflicts = Vec::new();
        let codec_cfg = self.config.mesh_codec_config();

        for path in all_paths {
            let b_aid = bmap.get(path).map(|e| e.artifact_id);
            let o_aid = omap.get(path).map(|e| e.artifact_id);
            let t_aid = tmap.get(path).map(|e| e.artifact_id);

            if o_aid == t_aid {
                continue;
            }
            if o_aid == b_aid {
                // Only theirs changed
                match tmap.get(path) {
                    Some(te) => {
                        self.materialize_and_stage_entry(te)?;
                        merged_paths.push(path.to_string());
                    }
                    None => {
                        let abs = self.abs_path(path);
                        if abs.exists() {
                            fs::remove_file(&abs)?;
                        }
                        self.index.upsert_staging(&StagingRow {
                            path: path.to_string(),
                            artifact_id: None,
                            hydration: Hydration::Eager,
                            op: "delete".to_string(),
                        })?;
                        self.index.delete_working_stat(path)?;
                        merged_paths.push(path.to_string());
                    }
                }
                continue;
            }
            if t_aid == b_aid {
                // Only ours changed -> keep ours
                continue;
            }

            // Both sides modified `path` differently!
            let kind = match (o_aid, t_aid) {
                (Some(oa), _) => self.objects.get::<Artifact>(&oa)?.kind,
                (None, Some(ta)) => self.objects.get::<Artifact>(&ta)?.kind,
                (None, None) => ArtifactKind::GenericBinary,
            };

            // Never attempt fake 3-way binary CAD/mesh merging (PLAN.md §1.5)
            if kind.is_binary_non_mergeable() {
                let rec = ConflictRecord {
                    path: path.to_string(),
                    base_artifact_id: b_aid,
                    ours_artifact_id: o_aid,
                    theirs_artifact_id: t_aid,
                    kind: format!("binary:{}", kind.as_str()),
                };
                self.index.upsert_conflict(&rec)?;
                conflicts.push(rec);
                continue;
            }

            // Try deterministic 3-way structured YAML/JSON merge when both sides exist
            if let (Some(oa), Some(ta)) = (o_aid, t_aid) {
                let is_structured = kind.is_structured_config()
                    || path.ends_with(".yaml")
                    || path.ends_with(".yml")
                    || path.ends_with(".json");
                if is_structured {
                    let base_val = match b_aid {
                        Some(ba) => {
                            let bytes = self.read_artifact_bytes(&ba)?;
                            parse_structured_bytes(&bytes).ok()
                        }
                        None => Some(serde_json::Value::Object(serde_json::Map::new())),
                    };
                    let ours_val = parse_structured_bytes(&self.read_artifact_bytes(&oa)?).ok();
                    let theirs_val = parse_structured_bytes(&self.read_artifact_bytes(&ta)?).ok();

                    if let (Some(bv), Some(ov), Some(tv)) = (base_val, ours_val, theirs_val) {
                        match merge_structured_3way(&bv, &ov, &tv) {
                            StructuredMergeOutcome::Merged(merged_val) => {
                                let out_bytes = serialize_structured_for_path(path, &merged_val)?;
                                let abs = self.abs_path(path);
                                atomic_write(&abs, &out_bytes)?;
                                let (aid, art, _, _) =
                                    self.ingest_bytes_with_config(path, &out_bytes, &codec_cfg)?;
                                self.index.upsert_staging(&StagingRow {
                                    path: path.to_string(),
                                    artifact_id: Some(aid),
                                    hydration: Hydration::Eager,
                                    op: "modify".to_string(),
                                })?;
                                let meta = fs::metadata(&abs)?;
                                self.index.upsert_working_stat(&WorkingStatRow {
                                    path: path.to_string(),
                                    mtime_ns: file_mtime_ns(&meta),
                                    size_bytes: meta.len(),
                                    artifact_id: aid,
                                    content_hash: art.content_hash,
                                    hydrated: true,
                                })?;
                                merged_paths.push(path.to_string());
                                continue;
                            }
                            StructuredMergeOutcome::Conflict { conflicting_keys } => {
                                let rec = ConflictRecord {
                                    path: path.to_string(),
                                    base_artifact_id: b_aid,
                                    ours_artifact_id: o_aid,
                                    theirs_artifact_id: t_aid,
                                    kind: format!("yaml_keys:{}", conflicting_keys.join(",")),
                                };
                                self.index.upsert_conflict(&rec)?;
                                conflicts.push(rec);
                                continue;
                            }
                        }
                    }
                }
            }

            // Fallback generic conflict
            let rec = ConflictRecord {
                path: path.to_string(),
                base_artifact_id: b_aid,
                ours_artifact_id: o_aid,
                theirs_artifact_id: t_aid,
                kind: format!("text:{}", kind.as_str()),
            };
            self.index.upsert_conflict(&rec)?;
            conflicts.push(rec);
        }

        atomic_write(
            &self.talos_dir.join(MERGE_HEAD_FILE),
            format!("{theirs_id}\n").as_bytes(),
        )?;

        if !conflicts.is_empty() {
            return Ok(MergeReport {
                status: "conflict".to_string(),
                snapshot_id: None,
                merged_paths,
                conflicts,
            });
        }

        let snap_id = self.commit(
            &format!("Merge '{branch_or_rev}'"),
            author,
            ActorType::Human,
            Vec::new(),
            None,
            Vec::new(),
        )?;
        Ok(MergeReport {
            status: "merged".to_string(),
            snapshot_id: Some(snap_id),
            merged_paths,
            conflicts: Vec::new(),
        })
    }

    /// Resolve a recorded merge conflict by choosing `--ours` or `--theirs`.
    pub fn resolve(&self, raw_path: &str, side: &str) -> Result<()> {
        let rel = self.normalize_rel_path(raw_path)?;
        let conflict = self.index.get_conflict(&rel)?.ok_or_else(|| {
            TalosError::InvalidOperation(format!("no unresolved conflict at '{rel}'"))
        })?;

        let chosen = match side {
            "ours" => conflict.ours_artifact_id,
            "theirs" => conflict.theirs_artifact_id,
            other => {
                return Err(TalosError::InvalidOperation(format!(
                    "resolve side must be 'ours' or 'theirs', got '{other}'"
                )));
            }
        };

        match chosen {
            Some(aid) => {
                let entry = TreeEntry {
                    path: rel.clone(),
                    artifact_id: aid,
                    mode: "0644".to_string(),
                    hydration: Hydration::Eager,
                };
                self.materialize_and_stage_entry(&entry)?;
            }
            None => {
                let abs = self.abs_path(&rel);
                if abs.exists() {
                    fs::remove_file(&abs)?;
                }
                self.index.upsert_staging(&StagingRow {
                    path: rel.clone(),
                    artifact_id: None,
                    hydration: Hydration::Eager,
                    op: "delete".to_string(),
                })?;
                self.index.delete_working_stat(&rel)?;
            }
        }
        self.index.delete_conflict(&rel)?;
        Ok(())
    }

    // ---- Binary Locks (`talos lock`, `talos unlock`) ----

    pub fn lock(&self, raw_path: &str, owner: Option<&str>, reason: &str) -> Result<LockRecord> {
        let rel = self.normalize_rel_path(raw_path)?;
        let (branch_opt, _) = self.read_head()?;
        let branch = branch_opt.unwrap_or_else(|| "detached".to_string());
        let explicit_owner = owner.map(str::to_string);
        let owner = explicit_owner
            .clone()
            .unwrap_or_else(|| self.effective_lock_owner());

        if let Some(existing) = self.index.get_lock(&rel)? {
            let owned = match explicit_owner.as_deref() {
                Some(o) => existing.owner == o,
                None => self.owns_lock(&existing.owner),
            };
            if !owned || existing.branch != branch {
                return Err(TalosError::PathLocked {
                    path: rel,
                    owner: existing.owner,
                    branch: existing.branch,
                });
            }
        }
        let rec = LockRecord {
            path: rel,
            owner,
            branch,
            reason: reason.to_string(),
            acquired_at: Utc::now().to_rfc3339(),
        };
        self.index.upsert_lock(&rec)?;
        Ok(rec)
    }

    pub fn unlock(&self, raw_path: &str, force: bool) -> Result<()> {
        let rel = self.normalize_rel_path(raw_path)?;
        if let Some(existing) = self.index.get_lock(&rel)? {
            if !force && !self.owns_lock(&existing.owner) {
                return Err(TalosError::PathLocked {
                    path: rel,
                    owner: existing.owner,
                    branch: existing.branch,
                });
            }
            self.index.delete_lock(&rel)?;
            Ok(())
        } else {
            Err(TalosError::InvalidOperation(format!(
                "path '{rel}' is not locked"
            )))
        }
    }

    // ---- Derivations & Lineage (`talos lineage`) ----

    pub fn record_derivation(&self, deriv: &Derivation) -> Result<Hash> {
        let id = self.objects.put(deriv)?;
        self.index.upsert_derivation(&id, deriv)?;

        let compute_json = serde_json::to_string(&deriv.compute).unwrap_or_else(|_| "{}".into());
        let _ = self.audit.append(&NewAuditEvent {
            event_kind: "derivation".into(),
            actor_type: deriv.actor.actor_type.as_str().into(),
            actor_id: deriv.actor.id.clone(),
            snapshot_id: String::new(),
            derivation_id: id.to_hex(),
            derivation_key: deriv.derivation_key.to_hex(),
            stage: deriv.stage.clone(),
            solver_digest: deriv.solver.digest.clone(),
            atr_units: deriv.compute.atr_units,
            cpu_core_hours: deriv.compute.cpu_core_hours,
            wall_seconds: deriv.compute.wall_seconds,
            mesh_cells: deriv.compute.mesh_cells,
            compute_json,
            gate_json: "{}".into(),
        })?;
        Ok(id)
    }

    pub fn lookup_derivation(&self, key: &Hash) -> Result<Option<(Hash, Derivation)>> {
        match self.index.lookup_derivation_by_key(key)? {
            Some(id) => {
                let d: Derivation = self.objects.get(&id)?;
                Ok(Some((id, d)))
            }
            None => Ok(None),
        }
    }

    /// Return all `Derivation` records attached to the snapshot resolved by `rev` (e.g. `main`).
    pub fn snapshot_derivations(&self, rev: &str) -> Result<Vec<(Hash, Derivation)>> {
        let snap_id = self.resolve_rev(rev)?;
        let snap: Snapshot = self.objects.get(&snap_id)?;
        let mut out = Vec::with_capacity(snap.derivations.len());
        for did in snap.derivations {
            if let Ok(d) = self.objects.get::<Derivation>(&did) {
                out.push((did, d));
            }
        }
        Ok(out)
    }

    /// Ingest a workspace file into CAS + Layout + Artifact without modifying staging.
    pub fn ingest_workspace_file(&self, raw_path: &str) -> Result<AddedFileReport> {
        let rel = self.normalize_rel_path(raw_path)?;
        let abs = self.abs_path(&rel);
        let meta = fs::metadata(&abs)?;
        let size_bytes = meta.len();
        let _mmap_holder: Option<Mmap>;
        let empty_slice: &[u8] = &[];
        let bytes: &[u8] = if size_bytes == 0 {
            _mmap_holder = None;
            empty_slice
        } else {
            let f = File::open(&abs)?;
            let mmap = unsafe { Mmap::map(&f)? };
            _mmap_holder = Some(mmap);
            _mmap_holder.as_ref().unwrap().as_ref()
        };
        let cfg = self.config.mesh_codec_config();
        let (artifact_id, artifact, encoding, fallback_reason) =
            self.ingest_bytes_with_config(&rel, bytes, &cfg)?;
        Ok(AddedFileReport {
            path: rel,
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes,
            kind: artifact.kind,
            encoding,
            hydration: if size_bytes >= self.config.repo.lazy_threshold_bytes {
                Hydration::Lazy
            } else {
                Hydration::Eager
            },
            fallback_reason,
        })
    }

    /// Materialize a stored `Artifact` by ID into a workspace-relative path (used on DAG cache hits).
    pub fn materialize_artifact_to_path(&self, artifact_id: &Hash, raw_path: &str) -> Result<()> {
        let rel = self.normalize_rel_path(raw_path)?;
        let art: Artifact = self.objects.get(artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        let abs = self.abs_path(&rel);
        // Fast skip if file already exists with exact content hash
        let already = abs.exists()
            && fs::metadata(&abs)
                .map(|m| m.len() == art.size_bytes)
                .unwrap_or(false)
            && hash_file(&abs)
                .map(|h| h == art.content_hash)
                .unwrap_or(false);
        if !already {
            decode_layout_to_file(&layout, &self.chunks, &abs)?;
        }
        Ok(())
    }

    /// Read an `Artifact` metadata object by ID.
    pub fn get_artifact(&self, artifact_id: &Hash) -> Result<Artifact> {
        self.objects.get(artifact_id)
    }

    /// Return all `TreeEntry` items for the snapshot resolved by `rev`.
    pub fn snapshot_tree(&self, rev: &str) -> Result<Tree> {
        let snap_id = self.resolve_rev(rev)?;
        let snap: Snapshot = self.objects.get(&snap_id)?;
        self.objects.get(&snap.tree_id)
    }

    /// Return the full `Snapshot` object + hash resolved by `rev`.
    pub fn get_snapshot(&self, rev: &str) -> Result<(Hash, Snapshot)> {
        let snap_id = self.resolve_rev(rev)?;
        let snap: Snapshot = self.objects.get(&snap_id)?;
        Ok((snap_id, snap))
    }

    /// Decode and return raw bytes of `rel_path` directly from historical snapshot `rev` (read-only).
    pub fn read_snapshot_file(&self, rev: &str, raw_path: &str) -> Result<Vec<u8>> {
        let rel = self.normalize_rel_path(raw_path)?;
        let tree = self.snapshot_tree(rev)?;
        let entry = tree
            .entries
            .iter()
            .find(|e| e.path == rel)
            .ok_or_else(|| TalosError::ObjectNotFound(format!("{rev}:{rel}")))?;
        self.read_artifact_bytes(&entry.artifact_id)
    }

    /// Decode a reduced-resolution UI `PreviewMesh` for `rel_path` in historical snapshot `rev`.
    pub fn mesh_preview_at_rev(
        &self,
        rev: &str,
        raw_path: &str,
        max_triangles: u32,
    ) -> Result<PreviewMesh> {
        let rel = self.normalize_rel_path(raw_path)?;
        let tree = self.snapshot_tree(rev)?;
        let entry = tree
            .entries
            .iter()
            .find(|e| e.path == rel)
            .ok_or_else(|| TalosError::ObjectNotFound(format!("{rev}:{rel}")))?;
        let art: Artifact = self.objects.get(&entry.artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        self.preview_layout(&rel, &layout, max_triangles)
    }

    /// List all stored `Derivation` objects in the index (for Audit & Compute Ledger views).
    pub fn list_all_derivations(&self) -> Result<Vec<(Hash, Derivation)>> {
        let ids = self.index.list_derivation_ids()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Ok(d) = self.objects.get::<Derivation>(&id) {
                out.push((id, d));
            }
        }
        out.sort_by(|a, b| b.1.created_at.cmp(&a.1.created_at));
        Ok(out)
    }

    /// Trace backward (upstream) and forward (downstream) through the Derivation DAG
    /// starting from a workspace path (resolved in HEAD) or an artifact/derivation hash.
    pub fn lineage(&self, target: &str) -> Result<LineageReport> {
        let target_hash = self.resolve_artifact_or_hash(target)?;

        let mut upstream = Vec::new();
        let mut seen_up_derivs: HashSet<Hash> = HashSet::new();
        let mut up_queue: VecDeque<Hash> = VecDeque::new();
        up_queue.push_back(target_hash);

        while let Some(art_id) = up_queue.pop_front() {
            // Find derivations that produced `art_id` (`direction = 'out'`)
            for edge in self.index.edges_for_artifact(&art_id, "out")? {
                if seen_up_derivs.insert(edge.derivation_id) {
                    let d: Derivation = self.objects.get(&edge.derivation_id)?;
                    for &in_aid in d.inputs.values() {
                        up_queue.push_back(in_aid);
                    }
                    upstream.push(LineageNode {
                        derivation_id: edge.derivation_id,
                        stage: d.stage,
                        profile: d.profile,
                        solver: format!("{}@{}", d.solver.name, d.solver.version),
                        inputs: d.inputs,
                        outputs: d.outputs,
                        metrics: d.metrics,
                        created_at: d.created_at,
                    });
                }
            }
        }

        let mut downstream = Vec::new();
        let mut seen_down_derivs: HashSet<Hash> = HashSet::new();
        let mut down_queue: VecDeque<Hash> = VecDeque::new();
        down_queue.push_back(target_hash);

        while let Some(art_id) = down_queue.pop_front() {
            // Find derivations that consumed `art_id` (`direction = 'in'`)
            for edge in self.index.edges_for_artifact(&art_id, "in")? {
                if seen_down_derivs.insert(edge.derivation_id) {
                    let d: Derivation = self.objects.get(&edge.derivation_id)?;
                    for &out_aid in d.outputs.values() {
                        down_queue.push_back(out_aid);
                    }
                    downstream.push(LineageNode {
                        derivation_id: edge.derivation_id,
                        stage: d.stage,
                        profile: d.profile,
                        solver: format!("{}@{}", d.solver.name, d.solver.version),
                        inputs: d.inputs,
                        outputs: d.outputs,
                        metrics: d.metrics,
                        created_at: d.created_at,
                    });
                }
            }
        }

        Ok(LineageReport {
            target: target.to_string(),
            target_hash,
            upstream,
            downstream,
        })
    }

    // ---- Garbage Collection (`talos gc` — Immediate Sweep!) ----

    /// Immediate mark-and-sweep GC reclaiming every unreferenced chunk, object, layout,
    /// snapshot, and unreferenced derivation for maximum disk/memory efficiency.
    pub fn gc(&self, dry_run: bool) -> Result<GcReport> {
        self.gc_with_roots(dry_run, &[])
    }

    /// Mark-and-sweep GC while preserving any additional caller-pinned snapshot roots
    /// (e.g., snapshots referenced by open pull requests or active server runs).
    pub fn gc_with_roots(&self, dry_run: bool, extra_roots: &[Hash]) -> Result<GcReport> {
        let mut live_snapshots: HashSet<Hash> = HashSet::new();
        let mut live_objects: HashSet<Hash> = HashSet::new();
        let mut live_content_hashes: HashSet<Hash> = HashSet::new();
        let mut live_derivations: HashSet<Hash> = HashSet::new();
        let mut live_chunks: HashSet<Hash> = HashSet::new();

        // 1. Collect root snapshots from HEAD, all refs, and caller-pinned extra roots.
        let mut snap_queue: VecDeque<Hash> = VecDeque::new();
        if let Some(h) = self.read_head()?.1 {
            if live_snapshots.insert(h) {
                snap_queue.push_back(h);
            }
        }
        for r in self.index.list_refs(None)? {
            if live_snapshots.insert(r.target_snapshot_id) {
                snap_queue.push_back(r.target_snapshot_id);
            }
        }
        for &h in extra_roots {
            if live_snapshots.insert(h) {
                snap_queue.push_back(h);
            }
        }

        // Collect root artifacts from staging and active conflicts.
        let mut live_artifacts: HashSet<Hash> = HashSet::new();
        for s in self.index.list_staging()? {
            if let Some(aid) = s.artifact_id {
                live_artifacts.insert(aid);
            }
        }
        for c in self.index.list_conflicts()? {
            for aid in [c.base_artifact_id, c.ours_artifact_id, c.theirs_artifact_id]
                .into_iter()
                .flatten()
            {
                live_artifacts.insert(aid);
            }
        }

        // 2. Walk snapshot DAG -> trees -> artifacts & derivations.
        while let Some(sid) = snap_queue.pop_front() {
            live_objects.insert(sid);
            if let Ok(snap) = self.objects.get::<Snapshot>(&sid) {
                for &p in &snap.parents {
                    if live_snapshots.insert(p) {
                        snap_queue.push_back(p);
                    }
                }
                live_objects.insert(snap.tree_id);
                if let Ok(tree) = self.objects.get::<Tree>(&snap.tree_id) {
                    for e in tree.entries {
                        live_artifacts.insert(e.artifact_id);
                    }
                }
                for did in snap.derivations {
                    if live_derivations.insert(did) {
                        live_objects.insert(did);
                        if let Ok(deriv) = self.objects.get::<Derivation>(&did) {
                            for &aid in deriv.inputs.values().chain(deriv.outputs.values()) {
                                live_artifacts.insert(aid);
                            }
                        }
                    }
                }
            }
        }

        // 3. Mark every live Artifact -> active Layout -> referenced chunks (MESH_CODEC_PLAN.md §3).
        for aid in live_artifacts {
            live_objects.insert(aid);
            if let Ok(art) = self.objects.get::<Artifact>(&aid) {
                live_content_hashes.insert(art.content_hash);
                if let Some(lrow) = self.index.get_layout(&art.content_hash)? {
                    live_objects.insert(lrow.layout_id);
                    let layout: Layout = self.objects.get(&lrow.layout_id)?;
                    layout.validate()?;
                    for ch in layout.referenced_chunks() {
                        live_chunks.insert(ch);
                    }
                }
            }
        }

        // 4. Sweep unreferenced chunks, objects, and SQLite rows immediately.
        let mut chunks_removed = 0usize;
        let mut objects_removed = 0usize;
        let mut layouts_removed = 0usize;
        let mut snapshots_removed = 0usize;
        let mut derivations_removed = 0usize;
        let mut bytes_reclaimed = 0u64;

        for ch in self.chunks.list_all()? {
            if !live_chunks.contains(&ch) {
                chunks_removed += 1;
                if dry_run {
                    bytes_reclaimed += self.chunks.disk_size(&ch).unwrap_or(0);
                } else {
                    bytes_reclaimed += self.chunks.delete(&ch)?;
                }
            }
        }

        for oh in self.objects.list_all()? {
            if !live_objects.contains(&oh) {
                objects_removed += 1;
                if dry_run {
                    bytes_reclaimed += fs::metadata(self.objects.object_path(&oh))
                        .map(|m| m.len())
                        .unwrap_or(0);
                } else {
                    bytes_reclaimed += self.objects.delete(&oh)?;
                }
            }
        }

        for lrow in self.index.list_layouts()? {
            if !live_content_hashes.contains(&lrow.content_hash) {
                layouts_removed += 1;
                if !dry_run {
                    self.index.delete_layout(&lrow.content_hash)?;
                }
            }
        }

        for sid in self.index.list_snapshot_ids()? {
            if !live_snapshots.contains(&sid) {
                snapshots_removed += 1;
                if !dry_run {
                    self.index.delete_snapshot_row(&sid)?;
                }
            }
        }

        for did in self.index.list_derivation_ids()? {
            if !live_derivations.contains(&did) {
                derivations_removed += 1;
                if !dry_run {
                    self.index.delete_derivation_row(&did)?;
                }
            }
        }

        Ok(GcReport {
            dry_run,
            live_snapshots: live_snapshots.len(),
            live_objects: live_objects.len(),
            live_chunks: live_chunks.len(),
            chunks_removed,
            objects_removed,
            layouts_removed,
            snapshots_removed,
            derivations_removed,
            bytes_reclaimed,
        })
    }

    // ---- Mesh Inspection, Verification & Reduced-Res UI Preview ----

    pub fn mesh_inspect(&self, path_or_hash: &str) -> Result<MeshInspectReport> {
        let ch = self.resolve_content_hash(path_or_hash)?;
        let row = self
            .index
            .get_layout(&ch)?
            .ok_or_else(|| TalosError::LayoutNotFound(ch.to_hex()))?;
        let layout = self.load_layout(&ch)?;
        Ok(inspect_layout(&layout, row.fallback_reason))
    }

    pub fn mesh_verify(&self, path_or_hash: &str) -> Result<VerifyReport> {
        let ch = self.resolve_content_hash(path_or_hash)?;
        let layout = self.load_layout(&ch)?;
        match &layout.body {
            LayoutBody::RawCdc { chunks } => {
                crate::cas::polymesh_delta::decode_raw_to(
                    &layout,
                    chunks,
                    &self.chunks,
                    &mut std::io::sink(),
                )?;
            }
            LayoutBody::PolyMeshDeltaV1 { .. } => {
                PolyMeshDecoder::default().verify(&layout, &self.chunks)?;
            }
            LayoutBody::UgridV1 { .. } => {
                ugrid::decode_to(&layout, &self.chunks, &mut std::io::sink())?;
            }
            _ => {
                decode_layout(&layout, &self.chunks)?;
            }
        }
        Ok(VerifyReport {
            content_hash: ch,
            encoding: layout.encoding_name().to_string(),
            size_bytes: layout.size_bytes,
            ok: true,
        })
    }

    pub fn mesh_preview(&self, path_or_hash: &str, max_triangles: u32) -> Result<PreviewMesh> {
        let ch = self.resolve_content_hash(path_or_hash)?;
        let layout = self.load_layout(&ch)?;
        self.preview_layout(path_or_hash, &layout, max_triangles)
    }

    fn preview_layout(
        &self,
        path: &str,
        layout: &Layout,
        max_triangles: u32,
    ) -> Result<PreviewMesh> {
        // Raw layouts preview as STL. A malformed UGRID is only recognizable by name.
        if matches!(layout.body, LayoutBody::RawCdc { .. }) && ugrid::is_ugrid_path(path) {
            return Err(TalosError::MeshCodec(
                "preview is unavailable for UGRID files stored as raw-cdc".into(),
            ));
        }
        decode_preview(layout, &self.chunks, max_triangles)
    }

    // ---- Tamper-Evident FIA ATR Audit Ledger (`talos audit`) ----

    pub fn audit_verify(&self) -> Result<AuditVerifyReport> {
        self.audit.verify()
    }

    pub fn audit_summary(
        &self,
        actor_type: Option<&str>,
        limit: usize,
    ) -> Result<AuditSummaryReport> {
        self.audit.summary(actor_type, limit)
    }

    // ---- Pluggable CAS Remote Sync (`talos remote|push|pull|clone`) ----

    pub fn remote_add(
        &mut self,
        name: &str,
        url: &str,
        endpoint: Option<String>,
        region: Option<String>,
    ) -> Result<RemoteSpec> {
        if name.trim().is_empty() {
            return Err(TalosError::InvalidOperation(
                "remote name cannot be empty".into(),
            ));
        }
        let spec = RemoteSpec {
            url: url.to_string(),
            endpoint,
            region,
        };
        self.config.remotes.insert(name.to_string(), spec.clone());
        self.config.save(&self.talos_dir.join(CONFIG_FILE))?;
        Ok(spec)
    }

    pub fn remote_remove(&mut self, name: &str) -> Result<bool> {
        let removed = self.config.remotes.remove(name).is_some();
        if removed {
            self.config.save(&self.talos_dir.join(CONFIG_FILE))?;
        }
        Ok(removed)
    }

    pub fn remote_list(&self) -> BTreeMap<String, RemoteSpec> {
        self.config.remotes.clone()
    }

    pub fn get_remote(&self, name: &str) -> Result<RemoteSpec> {
        self.config
            .remotes
            .get(name)
            .cloned()
            .ok_or_else(|| TalosError::InvalidOperation(format!("unknown remote '{name}'")))
    }

    pub fn check_remote_allowed(&self, url: &str) -> Result<()> {
        if self.config.repo.offline && is_network_url(url) {
            return Err(TalosError::OfflineMode(format!(
                "refusing network remote '{url}' while repo.offline = true"
            )));
        }
        Ok(())
    }

    /// Collect all deduplicated snapshots, objects, layouts, and chunks reachable from `rev`.
    pub fn collect_sync_inventory(&self, rev: &str) -> Result<SyncInventory> {
        let tip = self.resolve_rev(rev)?;
        let mut visited_snaps: BTreeSet<Hash> = BTreeSet::new();
        let mut snap_queue: Vec<Hash> = vec![tip];
        let mut objects_set: BTreeSet<Hash> = BTreeSet::new();
        let mut layouts_set: BTreeSet<Hash> = BTreeSet::new();
        let mut eager_chunks: BTreeSet<Hash> = BTreeSet::new();
        let mut lazy_chunks: BTreeSet<Hash> = BTreeSet::new();

        while let Some(sid) = snap_queue.pop() {
            if !visited_snaps.insert(sid) {
                continue;
            }
            objects_set.insert(sid);
            let snap: Snapshot = self.objects.get(&sid)?;
            for &p in &snap.parents {
                snap_queue.push(p);
            }

            objects_set.insert(snap.tree_id);
            let tree: Tree = self.objects.get(&snap.tree_id)?;
            for entry in &tree.entries {
                objects_set.insert(entry.artifact_id);
                let art: Artifact = self.objects.get(&entry.artifact_id)?;
                layouts_set.insert(art.content_hash);
                let layout = self.load_layout(&art.content_hash)?;
                for ch in layout.referenced_chunks() {
                    if entry.hydration == Hydration::Lazy {
                        lazy_chunks.insert(ch);
                    } else {
                        eager_chunks.insert(ch);
                    }
                }
            }

            for did in &snap.derivations {
                objects_set.insert(*did);
                if let Ok(d) = self.objects.get::<Derivation>(did) {
                    for aid in d.inputs.values().chain(d.outputs.values()) {
                        objects_set.insert(*aid);
                        if let Ok(art) = self.objects.get::<Artifact>(aid) {
                            layouts_set.insert(art.content_hash);
                            let layout = self.load_layout(&art.content_hash)?;
                            eager_chunks.extend(layout.referenced_chunks());
                        }
                    }
                }
            }
        }

        let mut all_chunks = eager_chunks.clone();
        all_chunks.extend(lazy_chunks.iter().copied());
        let only_lazy: Vec<Hash> = lazy_chunks
            .into_iter()
            .filter(|c| !eager_chunks.contains(c))
            .collect();

        Ok(SyncInventory {
            snapshot_id: tip,
            snapshots: visited_snaps.into_iter().collect(),
            objects: objects_set.into_iter().collect(),
            layouts: layouts_set.into_iter().collect(),
            chunks: all_chunks.into_iter().collect(),
            lazy_chunks: only_lazy,
        })
    }

    pub fn has_raw_blob(&self, kind: &str, h: &Hash) -> Result<bool> {
        match kind {
            "chunk" => Ok(self.chunks.exists(h)),
            "object" => Ok(self.objects.exists(h)),
            "layout" => Ok(self.index.get_layout(h)?.is_some()),
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }

    pub fn export_raw_blob(&self, kind: &str, h: &Hash) -> Result<Vec<u8>> {
        match kind {
            "chunk" => self.chunks.get_framed(h),
            "object" => {
                let p = self.objects.object_path(h);
                if !p.exists() {
                    return Err(TalosError::ObjectNotFound(h.to_hex()));
                }
                Ok(fs::read(p)?)
            }
            "layout" => {
                let row = self
                    .index
                    .get_layout(h)?
                    .ok_or_else(|| TalosError::LayoutNotFound(h.to_hex()))?;
                let p = self.objects.object_path(&row.layout_id);
                Ok(fs::read(p)?)
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }

    pub fn import_raw_blob(&self, kind: &str, h: &Hash, bytes: &[u8]) -> Result<()> {
        match kind {
            "chunk" => self.chunks.put_framed_verified(h, bytes),
            "object" => {
                let actual = Hash::of_bytes(bytes);
                if actual != *h {
                    return Err(TalosError::ChunkCorrupted {
                        expected: h.to_hex(),
                        actual: actual.to_hex(),
                    });
                }
                let p = self.objects.object_path(h);
                if !p.exists() {
                    atomic_write(&p, bytes)?;
                }
                Ok(())
            }
            "layout" => {
                let layout: Layout = serde_json::from_slice(bytes)?;
                if layout.content_hash != *h {
                    return Err(TalosError::ContentHashMismatch {
                        expected: h.to_hex(),
                        actual: layout.content_hash.to_hex(),
                    });
                }
                layout.validate()?;
                let layout_id = self.objects.put(&layout)?;
                self.index.upsert_layout(
                    &layout.content_hash,
                    layout.encoding_name(),
                    &layout_id,
                    None,
                )?;
                Ok(())
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }

    pub fn index_imported_snapshot(&self, snap_id: &Hash) -> Result<()> {
        let snap: Snapshot = self.objects.get(snap_id)?;
        self.index.insert_snapshot(snap_id, &snap)
    }

    pub fn index_imported_derivation(&self, deriv_id: &Hash) -> Result<()> {
        let deriv: Derivation = self.objects.get(deriv_id)?;
        self.index.upsert_derivation(deriv_id, &deriv)
    }

    pub fn set_branch_ref(&self, branch: &str, snap_id: &Hash) -> Result<()> {
        let clean = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        self.index.set_ref(&format!("refs/heads/{clean}"), snap_id)
    }

    pub fn set_remote_ref(&self, remote: &str, branch: &str, snap_id: &Hash) -> Result<()> {
        let clean = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        self.index
            .set_ref(&format!("refs/remotes/{remote}/{clean}"), snap_id)
    }

    pub fn get_ref(&self, ref_name: &str) -> Result<Option<Hash>> {
        self.index.get_ref(ref_name)
    }

    pub fn is_ancestor(&self, ancestor: &Hash, descendant: &Hash) -> Result<bool> {
        if ancestor == descendant {
            return Ok(true);
        }
        Ok(self.ancestor_distances(*descendant)?.contains_key(ancestor))
    }

    fn live_config(&self) -> RepoConfig {
        RepoConfig::load(&self.talos_dir.join(CONFIG_FILE)).unwrap_or_else(|_| self.config.clone())
    }

    pub fn effective_author(&self) -> String {
        let cfg = self.live_config();
        let global = GlobalConfig::load().unwrap_or_default();
        let env_author = std::env::var("TALOS_AUTHOR").ok();
        let env_user = std::env::var("USER").ok();
        cfg.resolve_author(&global, env_author.as_deref(), env_user.as_deref())
    }

    pub fn has_explicit_identity(&self) -> bool {
        let cfg = self.live_config();
        let global = GlobalConfig::load().unwrap_or_default();
        let env_author = std::env::var("TALOS_AUTHOR").ok();
        cfg.has_explicit_identity(&global, env_author.as_deref())
    }

    pub fn effective_lock_owner(&self) -> String {
        let cfg = self.live_config();
        let global = GlobalConfig::load().unwrap_or_default();
        let env_author = std::env::var("TALOS_AUTHOR").ok();
        let env_user = std::env::var("USER").ok();
        cfg.resolve_lock_owner(&global, env_author.as_deref(), env_user.as_deref())
    }

    pub fn owns_lock(&self, lock_owner: &str) -> bool {
        let cfg = self.live_config();
        let global = GlobalConfig::load().unwrap_or_default();
        let env_author = std::env::var("TALOS_AUTHOR").ok();
        let env_user = std::env::var("USER").ok();
        cfg.owns_lock(
            &global,
            env_author.as_deref(),
            env_user.as_deref(),
            lock_owner,
        )
    }

    pub fn config_get(&self, key: &str, global_only: bool) -> Result<Option<String>> {
        let global = GlobalConfig::load()?;
        if global_only {
            return global.get_key(key);
        }
        let cfg = self.live_config();
        if let Some(val) = cfg.get_key(key)? {
            return Ok(Some(val));
        }
        global.get_key(key)
    }

    /// Override the preference for this handle only. Never affects other projects.
    pub fn set_gpu_preference(&mut self, gpu: bool) {
        self.chunks.gpu = Some(gpu);
    }

    /// Save the project's mesh settings together using the normal atomic config write.
    pub fn configure_mesh(&mut self, gpu: Option<bool>, ugrid: bool, polymesh: bool) -> Result<()> {
        let mut config = self.live_config();
        config.compute.gpu = gpu;
        config.codec.ugrid = ugrid;
        config.codec.polymesh_delta = polymesh;
        config.save(&self.talos_dir.join(CONFIG_FILE))?;
        self.chunks.gpu = config.gpu_preference();
        self.config = config;
        Ok(())
    }

    pub fn config_set(&mut self, key: &str, value: &str, global: bool) -> Result<()> {
        if global {
            let mut g = GlobalConfig::load()?;
            g.set_key(key, value)?;
            g.save()?;
        } else {
            self.config = self.live_config();
            self.config.set_key(key, value)?;
            self.config.save(&self.talos_dir.join(CONFIG_FILE))?;
        }
        if key == "compute.gpu" {
            self.chunks.gpu = self.config.gpu_preference();
        }
        Ok(())
    }

    pub fn config_unset(&mut self, key: &str, global: bool) -> Result<bool> {
        let removed = if global {
            let mut g = GlobalConfig::load()?;
            let removed = g.unset_key(key)?;
            g.save()?;
            removed
        } else {
            self.config = self.live_config();
            let removed = self.config.unset_key(key)?;
            self.config.save(&self.talos_dir.join(CONFIG_FILE))?;
            removed
        };
        if key == "compute.gpu" {
            self.chunks.gpu = self.config.gpu_preference();
        }
        Ok(removed)
    }

    pub fn config_list(&self, global_only: bool) -> Result<BTreeMap<String, String>> {
        let global = GlobalConfig::load()?;
        let mut out = BTreeMap::new();
        if let Some(gpu) = global.compute.gpu {
            out.insert("compute.gpu".into(), gpu.to_string());
        }
        if let Some(u) = global.user.as_ref() {
            if let Some(name) = u.name.as_ref() {
                out.insert("user.name".into(), name.clone());
            }
            if let Some(email) = u.email.as_ref() {
                out.insert("user.email".into(), email.clone());
            }
        }
        if !global_only {
            let cfg = self.live_config();
            if let Some(gpu) = cfg.compute.gpu {
                out.insert("compute.gpu".into(), gpu.to_string());
            }
            for key in ["codec.ugrid", "codec.polymesh_delta"] {
                if cfg.get_key(key)?.as_deref() == Some("true") {
                    out.insert(key.into(), "true".into());
                }
            }
            if let Some(u) = cfg.user.as_ref() {
                if let Some(name) = u.name.as_ref() {
                    out.insert("user.name".into(), name.clone());
                }
                if let Some(email) = u.email.as_ref() {
                    out.insert("user.email".into(), email.clone());
                }
            }
        }
        Ok(out)
    }

    pub fn record_push(
        &self,
        actor_id: &str,
        branch: &str,
        old_tip: Option<&str>,
        new_tip: &str,
    ) -> Result<()> {
        self.audit.append(&NewAuditEvent {
            event_kind: "remote_push".into(),
            actor_type: "human".into(),
            actor_id: actor_id.into(),
            snapshot_id: new_tip.into(),
            derivation_id: String::new(),
            derivation_key: String::new(),
            stage: "push".into(),
            solver_digest: String::new(),
            atr_units: 0.0,
            cpu_core_hours: 0.0,
            wall_seconds: 0.0,
            mesh_cells: 0,
            compute_json: serde_json::json!({
                "branch": branch,
                "old_tip": old_tip,
                "new_tip": new_tip,
            })
            .to_string(),
            gate_json: "{}".into(),
        })?;
        Ok(())
    }

    pub fn compare_and_swap_branch(
        &self,
        branch: &str,
        expected: Option<&Hash>,
        target: &Hash,
    ) -> Result<bool> {
        let clean = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        self.index
            .compare_and_swap_ref(&format!("refs/heads/{clean}"), expected, target)
    }

    pub fn record_run(
        &self,
        actor_type: &str,
        actor_id: &str,
        snapshot_id: &str,
        summary: &str,
    ) -> Result<()> {
        self.audit.append(&NewAuditEvent {
            event_kind: "pipeline_run".into(),
            actor_type: actor_type.into(),
            actor_id: actor_id.into(),
            snapshot_id: snapshot_id.into(),
            derivation_id: String::new(),
            derivation_key: String::new(),
            stage: "run".into(),
            solver_digest: String::new(),
            atr_units: 0.0,
            cpu_core_hours: 0.0,
            wall_seconds: 0.0,
            mesh_cells: 0,
            compute_json: summary.into(),
            gate_json: "{}".into(),
        })?;
        Ok(())
    }

    /// Push a local branch to a configured `LocalFsRemote` (`file://` or directory path).
    pub fn push_local_remote(&self, remote_name: &str, branch: Option<&str>) -> Result<SyncReport> {
        let spec = self.get_remote(remote_name)?;
        self.check_remote_allowed(&spec.url)?;
        if is_network_url(&spec.url) {
            return Err(TalosError::InvalidOperation(format!(
                "remote '{remote_name}' uses network URL '{}'; use the S3/R2 sync driver",
                spec.url
            )));
        }
        let target_branch = match branch {
            Some(b) => b.to_string(),
            None => self.read_head()?.0.unwrap_or_else(|| "main".to_string()),
        };
        let backend = LocalFsRemote::open_or_create(strip_file_url(&spec.url))?;
        push_to_backend(self, &backend, remote_name, &target_branch)
    }

    /// Pull a branch from a configured `LocalFsRemote` (`file://` or directory path).
    pub fn pull_local_remote(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        lazy: bool,
    ) -> Result<SyncReport> {
        let spec = self.get_remote(remote_name)?;
        self.check_remote_allowed(&spec.url)?;
        if is_network_url(&spec.url) {
            return Err(TalosError::InvalidOperation(format!(
                "remote '{remote_name}' uses network URL '{}'; use the S3/R2 sync driver",
                spec.url
            )));
        }
        let target_branch = match branch {
            Some(b) => b.to_string(),
            None => self.read_head()?.0.unwrap_or_else(|| "main".to_string()),
        };
        let backend = LocalFsRemote::open_or_create(strip_file_url(&spec.url))?;
        pull_from_backend(self, &backend, remote_name, &target_branch, lazy)
    }

    /// Clone a repository from a `LocalFsRemote` (`file://` or directory path) into `dest`.
    pub fn clone_local_remote(
        source_url: &str,
        dest: impl AsRef<Path>,
        branch: &str,
        lazy: bool,
    ) -> Result<(Self, SyncReport)> {
        if is_network_url(source_url) {
            return Err(TalosError::InvalidOperation(format!(
                "source URL '{source_url}' requires network S3/R2 driver"
            )));
        }
        let mut repo = Self::init(dest, false)?;
        repo.remote_add("origin", source_url, None, None)?;
        let report = repo.pull_local_remote("origin", Some(branch), lazy)?;
        repo.checkout(branch, lazy, true)?;
        Ok((repo, report))
    }

    // ---- Internal Helpers ----

    pub fn load_layout(&self, content_hash: &Hash) -> Result<Layout> {
        let row = self
            .index
            .get_layout(content_hash)?
            .ok_or_else(|| TalosError::LayoutNotFound(content_hash.to_hex()))?;
        let layout: Layout = self.objects.get(&row.layout_id)?;
        if layout.content_hash != *content_hash {
            return Err(TalosError::ContentHashMismatch {
                expected: content_hash.to_hex(),
                actual: layout.content_hash.to_hex(),
            });
        }
        layout.validate()?;
        Ok(layout)
    }

    pub fn read_artifact_bytes(&self, artifact_id: &Hash) -> Result<Vec<u8>> {
        let art: Artifact = self.objects.get(artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        decode_layout(&layout, &self.chunks)
    }

    fn materialize_and_stage_entry(&self, entry: &TreeEntry) -> Result<()> {
        let art: Artifact = self.objects.get(&entry.artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        let abs = self.abs_path(&entry.path);
        decode_layout_to_file(&layout, &self.chunks, &abs)?;
        let meta = fs::metadata(&abs)?;
        self.index.upsert_staging(&StagingRow {
            path: entry.path.clone(),
            artifact_id: Some(entry.artifact_id),
            hydration: entry.hydration,
            op: "modify".to_string(),
        })?;
        self.index.upsert_working_stat(&WorkingStatRow {
            path: entry.path.clone(),
            mtime_ns: file_mtime_ns(&meta),
            size_bytes: meta.len(),
            artifact_id: entry.artifact_id,
            content_hash: art.content_hash,
            hydrated: true,
        })?;
        Ok(())
    }

    fn resolve_content_hash(&self, path_or_hash: &str) -> Result<Hash> {
        if path_or_hash.len() == 64 {
            if let Ok(h) = Hash::from_hex(path_or_hash) {
                if self.index.get_layout(&h)?.is_some() {
                    return Ok(h);
                }
                if let Ok(art) = self.objects.get::<Artifact>(&h) {
                    return Ok(art.content_hash);
                }
            }
        }
        let rel = self.normalize_rel_path(path_or_hash)?;
        if let Some(ws) = self.index.get_working_stat(&rel)? {
            return Ok(ws.content_hash);
        }
        if let Some(tree) = self.head_tree()? {
            if let Some(e) = tree.entry_map().get(rel.as_str()) {
                let art: Artifact = self.objects.get(&e.artifact_id)?;
                return Ok(art.content_hash);
            }
        }
        Err(TalosError::LayoutNotFound(path_or_hash.to_string()))
    }

    fn resolve_artifact_or_hash(&self, target: &str) -> Result<Hash> {
        if target.len() == 64 {
            if let Ok(h) = Hash::from_hex(target) {
                return Ok(h);
            }
        }
        let rel = self.normalize_rel_path(target)?;
        if let Some(tree) = self.head_tree()? {
            if let Some(e) = tree.entry_map().get(rel.as_str()) {
                return Ok(e.artifact_id);
            }
        }
        if let Some(ws) = self.index.get_working_stat(&rel)? {
            return Ok(ws.artifact_id);
        }
        Err(TalosError::ObjectNotFound(target.to_string()))
    }

    fn find_lca(&self, a: Hash, b: Hash) -> Result<Option<Hash>> {
        let dists_a = self.ancestor_distances(a)?;
        let dists_b = self.ancestor_distances(b)?;
        let mut best: Option<(Hash, usize)> = None;
        for (id, da) in dists_a {
            if let Some(&db) = dists_b.get(&id) {
                let score = da + db;
                if best.map(|(_, s)| score < s).unwrap_or(true) {
                    best = Some((id, score));
                }
            }
        }
        Ok(best.map(|(h, _)| h))
    }

    fn ancestor_distances(&self, start: Hash) -> Result<HashMap<Hash, usize>> {
        let mut dists = HashMap::new();
        let mut q = VecDeque::new();
        dists.insert(start, 0usize);
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            let d = dists[&cur];
            let snap: Snapshot = self.objects.get(&cur)?;
            for p in snap.parents {
                if let std::collections::hash_map::Entry::Vacant(e) = dists.entry(p) {
                    e.insert(d + 1);
                    q.push_back(p);
                }
            }
        }
        Ok(dists)
    }

    fn walk_workspace(&self, ignore: &IgnoreMatcher) -> Result<Vec<String>> {
        let mut files = Vec::new();
        for entry in walkdir::WalkDir::new(&self.root)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                let name = e.file_name().to_string_lossy();
                if name == ".talos" || name == ".git" {
                    return false;
                }
                if let Ok(rel) = e.path().strip_prefix(&self.root) {
                    let posix = rel.to_string_lossy().replace('\\', "/");
                    return !ignore.is_ignored(&posix);
                }
                true
            })
        {
            let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
            if entry.file_type().is_file() {
                if let Ok(rel) = entry.path().strip_prefix(&self.root) {
                    let posix = rel.to_string_lossy().replace('\\', "/");
                    if !ignore.is_ignored(&posix) {
                        files.push(posix);
                    }
                }
            }
        }
        files.sort();
        Ok(files)
    }
}

fn matches_working_stat(
    stat: &WorkingStatRow,
    artifact_id: Hash,
    path: &Path,
    meta: &fs::Metadata,
) -> Result<bool> {
    // Small files such as boundary and zone lists can be rewritten in the same
    // filesystem clock tick without changing length. Confirm those cheaply,
    // preserving the stat-only fast path for large mesh payloads.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::generate_parametric_wing_stl;
    use crate::objects::{Actor, ComputeStats, SolverRef};

    #[test]
    fn full_vcs_workflow_branch_diff_lock_merge_lazy_lineage_gc() {
        let dir = tempfile::tempdir().unwrap();
        let repo = TalosRepo::init(dir.path(), true).unwrap();

        // Write initial vehicle.yaml + 3D rear wing STL + large lazy CFD file
        fs::create_dir_all(dir.path().join("params")).unwrap();
        fs::create_dir_all(dir.path().join("cad")).unwrap();
        fs::create_dir_all(dir.path().join("runs")).unwrap();

        fs::write(
            dir.path().join("params/vehicle.yaml"),
            "rear_wing:\n  flap_aoa_deg: 12.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 215.0\n",
        )
        .unwrap();
        let wing_v1 = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
        fs::write(dir.path().join("cad/rear_wing.stl"), &wing_v1).unwrap();
        fs::write(dir.path().join("runs/field.vtk"), vec![7u8; 256 * 1024]).unwrap();

        let added = repo
            .add(
                &["params/vehicle.yaml".into(), "cad/rear_wing.stl".into()],
                &AddOptions::default(),
            )
            .unwrap();
        assert_eq!(added.len(), 2);
        let stl_rep = added
            .iter()
            .find(|a| a.path == "cad/rear_wing.stl")
            .unwrap();
        assert_eq!(stl_rep.encoding, "mesh-cells-v1");
        assert_eq!(stl_rep.fallback_reason, None);

        // Stage CFD field as lazy
        let lazy_added = repo
            .add(
                &["runs/field.vtk".into()],
                &AddOptions {
                    lazy: true,
                    ..AddOptions::default()
                },
            )
            .unwrap();
        assert_eq!(lazy_added[0].hydration, Hydration::Lazy);

        let snap1 = repo
            .commit(
                "Initial car baseline",
                None,
                ActorType::Human,
                vec![],
                None,
                vec!["v1".into()],
            )
            .unwrap();

        // Verify mesh inspect, verify, and low-res preview
        let inspect = repo.mesh_inspect("cad/rear_wing.stl").unwrap();
        assert_eq!(inspect.encoding, "mesh-cells-v1");
        assert_eq!(inspect.aux_mode.as_deref(), Some("trivial"));
        assert_eq!(inspect.ord_mode.as_deref(), Some("identity"));
        assert!(repo.mesh_verify("cad/rear_wing.stl").unwrap().ok);
        let preview = repo.mesh_preview("cad/rear_wing.stl", 500).unwrap();
        assert!(preview.preview_triangle_count <= 500);

        // Create branch exp-wing & modify wing AoA + flap_aoa_deg
        repo.branch_create("exp-wing", None).unwrap();
        repo.checkout("exp-wing", false, false).unwrap();

        // Lock CAD on exp-wing
        repo.lock("cad/rear_wing.stl", None, "testing +6 deg flap")
            .unwrap();

        let wing_v2 = generate_parametric_wing_stl(1200.0, 350.0, 18.0, 60, 24, true);
        fs::write(dir.path().join("cad/rear_wing.stl"), &wing_v2).unwrap();
        fs::write(
            dir.path().join("params/vehicle.yaml"),
            "rear_wing:\n  flap_aoa_deg: 18.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 215.0\n",
        )
        .unwrap();

        repo.add(
            &["params/vehicle.yaml".into(), "cad/rear_wing.stl".into()],
            &AddOptions::default(),
        )
        .unwrap();

        // Record a Derivation linked to wing_v2 -> aero_polar
        let wing_v2_aid = repo
            .index()
            .get_working_stat("cad/rear_wing.stl")
            .unwrap()
            .unwrap()
            .artifact_id;
        let (polar_aid, _, _, _) = repo
            .ingest_bytes_with_config(
                "build/aero_polar.json",
                br#"{"cl": -2.95, "cd": 0.94}"#,
                &repo.config().mesh_codec_config(),
            )
            .unwrap();
        let mut inputs = BTreeMap::new();
        inputs.insert("geometry".to_string(), wing_v2_aid);
        let mut outputs = BTreeMap::new();
        outputs.insert("aero_polar".to_string(), polar_aid);
        let params = serde_json::json!({"velocity_ms": 30.0});
        let dkey = Derivation::compute_key("aero", &inputs, &params, "neuralfoil@1.0");
        let deriv = Derivation {
            obj_type: "derivation".to_string(),
            derivation_key: dkey,
            stage: "aero".to_string(),
            profile: "fast".to_string(),
            inputs,
            params,
            solver: SolverRef {
                name: "neuralfoil".into(),
                version: "1.0".into(),
                digest: "neuralfoil@1.0".into(),
            },
            outputs,
            metrics: serde_json::json!({"cl": -2.95, "cd": 0.94}),
            compute: ComputeStats::default(),
            actor: Actor {
                actor_type: ActorType::Human,
                id: "tanmay".into(),
            },
            created_at: Utc::now().to_rfc3339(),
        };
        let did = repo.record_derivation(&deriv).unwrap();
        assert!(repo.lookup_derivation(&dkey).unwrap().is_some());

        let snap2 = repo
            .commit(
                "Increase rear wing flap to 18 deg",
                None,
                ActorType::Human,
                vec![did],
                None,
                vec![],
            )
            .unwrap();
        assert_ne!(snap1, snap2);

        // Lineage check: backward from polar_aid reaches aero derivation, forward from wing_v2 reaches it!
        let lin_up = repo.lineage(&polar_aid.to_hex()).unwrap();
        assert_eq!(lin_up.upstream.len(), 1);
        assert_eq!(lin_up.upstream[0].stage, "aero");
        let lin_down = repo.lineage("cad/rear_wing.stl").unwrap();
        assert_eq!(lin_down.downstream.len(), 1);

        // Semantic YAML + 3D Mesh Diff between main and exp-wing!
        let diff = repo.diff("main", "exp-wing", false).unwrap();
        assert_eq!(diff.files.len(), 2);
        let yaml_diff = diff
            .files
            .iter()
            .find(|f| f.path == "params/vehicle.yaml")
            .unwrap();
        let pdiffs = yaml_diff.param_diffs.as_ref().unwrap();
        assert_eq!(pdiffs[0].key_path, "rear_wing.flap_aoa_deg");
        assert_eq!(pdiffs[0].numeric_delta, Some(6.0));
        assert_eq!(pdiffs[0].pct_delta, Some(50.0));

        let stl_diff = diff
            .files
            .iter()
            .find(|f| f.path == "cad/rear_wing.stl")
            .unwrap();
        let mdiff = stl_diff.mesh_diff.as_ref().unwrap();
        assert!(!mdiff.geometry_identical);
        assert!(mdiff.max_dev_mm > 5.0);

        // Switch back to main with --lazy: runs/field.vtk is unmaterialized, then hydrate restores it!
        repo.checkout("main", true, false).unwrap();
        assert!(!dir.path().join("runs/field.vtk").exists());
        assert_eq!(
            fs::read(dir.path().join("cad/rear_wing.stl")).unwrap(),
            wing_v1
        );
        let st_lazy = repo.status().unwrap();
        assert_eq!(st_lazy.lazy_unhydrated, vec!["runs/field.vtk"]);
        assert!(st_lazy.deleted.is_empty());

        repo.hydrate(&["runs/field.vtk".into()]).unwrap();
        assert!(dir.path().join("runs/field.vtk").exists());
        assert_eq!(
            fs::read(dir.path().join("runs/field.vtk")).unwrap().len(),
            256 * 1024
        );

        // Lock enforcement: main cannot modify cad/rear_wing.stl locked on exp-wing!
        let lock_err = repo.add(&["cad/rear_wing.stl".into()], &AddOptions::default());
        assert!(matches!(lock_err, Err(TalosError::PathLocked { .. })));

        // Unlock and test structured YAML merge + binary STL conflict + resolve
        repo.unlock("cad/rear_wing.stl", true).unwrap();
        fs::write(
            dir.path().join("params/vehicle.yaml"),
            "rear_wing:\n  flap_aoa_deg: 12.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 208.0\n",
        )
        .unwrap();
        let wing_main_edit = generate_parametric_wing_stl(1200.0, 350.0, 10.0, 60, 24, true);
        fs::write(dir.path().join("cad/rear_wing.stl"), &wing_main_edit).unwrap();
        repo.add(
            &["params/vehicle.yaml".into(), "cad/rear_wing.stl".into()],
            &AddOptions::default(),
        )
        .unwrap();
        repo.commit(
            "Reduce mass to 208kg and try 10 deg flap",
            None,
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();

        let mrep = repo.merge("exp-wing", None).unwrap();
        assert_eq!(mrep.status, "conflict");
        // YAML merged cleanly (flap_aoa=18, mass=208)! Only binary STL conflicted!
        assert!(mrep
            .merged_paths
            .contains(&"params/vehicle.yaml".to_string()));
        assert_eq!(mrep.conflicts.len(), 1);
        assert_eq!(mrep.conflicts[0].path, "cad/rear_wing.stl");

        let merged_yaml = fs::read_to_string(dir.path().join("params/vehicle.yaml")).unwrap();
        assert!(merged_yaml.contains("18.0") && merged_yaml.contains("208.0"));

        // Resolve binary CAD conflict explicitly via --theirs and commit merge
        repo.resolve("cad/rear_wing.stl", "theirs").unwrap();
        assert_eq!(
            fs::read(dir.path().join("cad/rear_wing.stl")).unwrap(),
            wing_v2
        );
        repo.commit(
            "Resolve rear_wing STL keeping exp-wing 18 deg",
            None,
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();

        // Immediate-sweep GC: create an unreferenced branch, commit garbage, delete branch, GC sweeps it!
        repo.branch_create("throwaway", None).unwrap();
        repo.checkout("throwaway", false, false).unwrap();
        fs::write(dir.path().join("temp_blob.bin"), vec![99u8; 100_000]).unwrap();
        repo.add(&["temp_blob.bin".into()], &AddOptions::default())
            .unwrap();
        repo.commit(
            "throwaway commit",
            None,
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();
        repo.checkout("main", false, false).unwrap();
        repo.branch_delete("throwaway").unwrap();

        let gc_dry = repo.gc(true).unwrap();
        assert!(gc_dry.chunks_removed >= 1);
        assert!(gc_dry.snapshots_removed >= 1);
        let gc_real = repo.gc(false).unwrap();
        assert!(gc_real.chunks_removed >= 1);
        assert!(gc_real.bytes_reclaimed > 0);
        // Live mesh still verifies byte-exact after GC!
        assert!(repo.mesh_verify("cad/rear_wing.stl").unwrap().ok);
    }
}
