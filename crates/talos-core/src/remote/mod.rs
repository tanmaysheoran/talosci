//! Pluggable CAS Remote Sync Backend (`RemoteBackend` trait + `LocalFsRemote` +
//! deduplicated `push` / `pull` / `clone` engine, PLAN.md §1.4 & §4 Phase 4).
//!
//! Remote key layout (shared identically by `LocalFsRemote` and S3/R2/MinIO SigV4 adapter):
//!   - `chunks/<h[0..2]>/<h>`   — raw Zstd-framed CAS chunk blob (zero recompression)
//!   - `objects/<h[0..2]>/<h>`  — canonical JSON object (Snapshot / Tree / Artifact / Derivation)
//!   - `layouts/<h[0..2]>/<h>`  — canonical `Layout` JSON (including `mesh-cells-v1` cells)
//!   - `refs/heads/<branch>`    — 64-hex snapshot hash

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cas::{atomic_write, Hash};
use crate::error::{Result, TalosError};
use crate::objects::{Artifact, Derivation, Hydration, Snapshot, Tree};
use crate::repo::TalosRepo;

/// Pluggable object/chunk remote storage backend.
pub trait RemoteBackend {
    fn exists(&self, key: &str) -> Result<bool>;
    fn get(&self, key: &str) -> Result<Vec<u8>>;
    fn put(&self, key: &str, data: &[u8]) -> Result<()>;
    fn list_refs(&self) -> Result<BTreeMap<String, Hash>>;
    fn get_ref(&self, ref_name: &str) -> Result<Option<Hash>>;
    fn put_ref(&self, ref_name: &str, target: &Hash) -> Result<()>;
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

/// Local filesystem / NFS / shared HPC mount CAS remote backend.
#[derive(Debug, Clone)]
pub struct LocalFsRemote {
    root: PathBuf,
}

impl LocalFsRemote {
    pub(crate) fn open(path: PathBuf) -> Self {
        Self { root: path }
    }

    pub fn open_or_create(path: impl AsRef<Path>) -> Result<Self> {
        let root = path.as_ref().to_path_buf();
        fs::create_dir_all(root.join("chunks"))?;
        fs::create_dir_all(root.join("objects"))?;
        fs::create_dir_all(root.join("layouts"))?;
        fs::create_dir_all(root.join("refs/heads"))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn key_path(&self, key: &str) -> PathBuf {
        let mut p = self.root.clone();
        for seg in key.split('/') {
            if !seg.is_empty() && seg != "." && seg != ".." {
                p.push(seg);
            }
        }
        p
    }
}

impl RemoteBackend for LocalFsRemote {
    fn exists(&self, key: &str) -> Result<bool> {
        Ok(self.key_path(key).is_file())
    }

    fn get(&self, key: &str) -> Result<Vec<u8>> {
        let p = self.key_path(key);
        if !p.is_file() {
            return Err(TalosError::ObjectNotFound(format!("remote key '{key}'")));
        }
        Ok(fs::read(p)?)
    }

    fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        let p = self.key_path(key);
        if p.is_file() {
            return Ok(());
        }
        atomic_write(&p, data)
    }

    fn list_refs(&self) -> Result<BTreeMap<String, Hash>> {
        let mut out = BTreeMap::new();
        let heads = self.root.join("refs/heads");
        if heads.is_dir() {
            collect_refs_recursive(&heads, "refs/heads", &mut out)?;
        }
        let tags = self.root.join("refs/tags");
        if tags.is_dir() {
            collect_refs_recursive(&tags, "refs/tags", &mut out)?;
        }
        Ok(out)
    }

    fn get_ref(&self, ref_name: &str) -> Result<Option<Hash>> {
        let p = self.key_path(ref_name);
        if !p.is_file() {
            return Ok(None);
        }
        let txt = fs::read_to_string(p)?;
        let h = Hash::from_hex(txt.trim())?;
        Ok(Some(h))
    }

    fn put_ref(&self, ref_name: &str, target: &Hash) -> Result<()> {
        let p = self.key_path(ref_name);
        atomic_write(&p, format!("{}\n", target.to_hex()).as_bytes())
    }
}

fn collect_refs_recursive(
    dir: &Path,
    prefix: &str,
    out: &mut BTreeMap<String, Hash>,
) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = format!("{prefix}/{name}");
        let p = entry.path();
        if p.is_dir() {
            collect_refs_recursive(&p, &rel, out)?;
        } else if p.is_file() {
            let txt = fs::read_to_string(&p)?;
            if let Ok(h) = Hash::from_hex(txt.trim()) {
                out.insert(rel, h);
            }
        }
    }
    Ok(())
}

/// Push a branch (and all reachable deduplicated objects, layouts, and chunks) to `backend`.
pub fn push_to_backend(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    branch: &str,
) -> Result<SyncReport> {
    let inv = repo.collect_sync_inventory(branch)?;

    let mut objects_transferred = 0usize;
    let mut objects_skipped = 0usize;
    let mut layouts_transferred = 0usize;
    let mut layouts_skipped = 0usize;
    let mut chunks_transferred = 0usize;
    let mut chunks_skipped = 0usize;
    let mut bytes_transferred = 0u64;
    let mut bytes_deduplicated = 0u64;

    // 1. Upload chunks first (so remote refs never point to missing chunks!)
    for ch in &inv.chunks {
        let key = chunk_key(ch);
        let raw = repo.export_raw_blob("chunk", ch)?;
        if backend.exists(&key)? {
            chunks_skipped += 1;
            bytes_deduplicated += raw.len() as u64;
        } else {
            backend.put(&key, &raw)?;
            chunks_transferred += 1;
            bytes_transferred += raw.len() as u64;
        }
    }

    // 2. Upload layouts
    for lh in &inv.layouts {
        let key = layout_key(lh);
        let raw = repo.export_raw_blob("layout", lh)?;
        if backend.exists(&key)? {
            layouts_skipped += 1;
            bytes_deduplicated += raw.len() as u64;
        } else {
            backend.put(&key, &raw)?;
            layouts_transferred += 1;
            bytes_transferred += raw.len() as u64;
        }
    }

    // 3. Upload objects (Artifacts, Trees, Derivations, Snapshots)
    for oh in &inv.objects {
        let key = object_key(oh);
        let raw = repo.export_raw_blob("object", oh)?;
        if backend.exists(&key)? {
            objects_skipped += 1;
            bytes_deduplicated += raw.len() as u64;
        } else {
            backend.put(&key, &raw)?;
            objects_transferred += 1;
            bytes_transferred += raw.len() as u64;
        }
    }

    // 4. Atomically update remote branch ref last
    let ref_name = if branch.starts_with("refs/") {
        branch.to_string()
    } else {
        format!("refs/heads/{branch}")
    };
    backend.put_ref(&ref_name, &inv.snapshot_id)?;

    Ok(SyncReport {
        direction: "push".into(),
        remote: remote_name.into(),
        branch: branch.into(),
        snapshot_id: inv.snapshot_id,
        objects_transferred,
        objects_skipped,
        layouts_transferred,
        layouts_skipped,
        chunks_transferred,
        chunks_skipped,
        lazy_chunks_deferred: 0,
        bytes_transferred,
        bytes_deduplicated,
    })
}

/// Pull a branch (and all missing objects, layouts, and non-lazy chunks) from `backend`.
pub fn pull_from_backend(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    branch: &str,
    lazy: bool,
) -> Result<SyncReport> {
    let ref_name = if branch.starts_with("refs/") {
        branch.to_string()
    } else {
        format!("refs/heads/{branch}")
    };
    let tip = backend
        .get_ref(&ref_name)?
        .ok_or_else(|| TalosError::RefNotFound(format!("{remote_name}/{branch}")))?;

    let mut objects_transferred = 0usize;
    let mut objects_skipped = 0usize;
    let mut layouts_transferred = 0usize;
    let mut layouts_skipped = 0usize;
    let mut chunks_transferred = 0usize;
    let mut chunks_skipped = 0usize;
    let mut lazy_chunks_deferred = 0usize;
    let mut bytes_transferred = 0u64;
    let mut bytes_deduplicated = 0u64;

    // BFS over snapshot ancestors to pull all missing metadata & chunks
    let mut visited_snaps: BTreeSet<Hash> = BTreeSet::new();
    let mut snap_queue: Vec<Hash> = vec![tip];
    let mut fetched_snaps: Vec<Hash> = Vec::new();
    let mut fetched_derivs: Vec<Hash> = Vec::new();
    let mut needed_layouts: BTreeSet<(Hash, bool)> = BTreeSet::new(); // (content_hash, is_lazy)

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

        // Pull Tree & Artifacts
        let raw_tree = ensure_object(&snap.tree_id)?;
        let tree: Tree = serde_json::from_slice(&raw_tree)?;
        for entry in &tree.entries {
            let raw_art = ensure_object(&entry.artifact_id)?;
            let art: Artifact = serde_json::from_slice(&raw_art)?;
            let defer = lazy && entry.hydration == Hydration::Lazy;
            needed_layouts.insert((art.content_hash, defer));
        }

        // Pull Derivations + their referenced input/output artifacts
        for did in &snap.derivations {
            let raw_d = ensure_object(did)?;
            let d: Derivation = serde_json::from_slice(&raw_d)?;
            fetched_derivs.push(*did);
            for aid in d.inputs.values().chain(d.outputs.values()) {
                if let Ok(raw_art) = ensure_object(aid) {
                    if let Ok(art) = serde_json::from_slice::<Artifact>(&raw_art) {
                        needed_layouts.insert((art.content_hash, false));
                    }
                }
            }
        }
    }

    // Deduplicate layouts (eager wins over lazy if same content_hash appears in both)
    let mut layout_lazy_map: BTreeMap<Hash, bool> = BTreeMap::new();
    for (ch, defer) in needed_layouts {
        layout_lazy_map
            .entry(ch)
            .and_modify(|existing| *existing = *existing && defer)
            .or_insert(defer);
    }

    // Different layouts (including a delta and its historical base) can share
    // chunks. An eager reference wins before any lazy-only chunks are counted.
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
        layout.validate_polymesh_delta()?;
        for ch in layout.referenced_chunks() {
            if !seen_chunks.insert(ch) {
                continue;
            }
            if defer_chunks {
                lazy_chunks_deferred += 1;
                continue;
            }
            if repo.has_raw_blob("chunk", &ch)? {
                chunks_skipped += 1;
                if let Ok(existing) = repo.export_raw_blob("chunk", &ch) {
                    bytes_deduplicated += existing.len() as u64;
                }
            } else {
                let raw_chunk = backend.get(&chunk_key(&ch))?;
                repo.import_raw_blob("chunk", &ch, &raw_chunk)?;
                chunks_transferred += 1;
                bytes_transferred += raw_chunk.len() as u64;
            }
        }
    }

    // Index all pulled snapshots & derivations into SQLite and update branch ref
    for sid in &fetched_snaps {
        repo.index_imported_snapshot(sid)?;
    }
    for did in &fetched_derivs {
        repo.index_imported_derivation(did)?;
    }
    let clean_branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
    repo.set_remote_ref(remote_name, clean_branch, &tip)?;

    let local_tip = repo.get_ref(&format!("refs/heads/{clean_branch}"))?;
    match local_tip {
        None => {
            repo.set_branch_ref(clean_branch, &tip)?;
        }
        Some(local) if local == tip => {}
        Some(local) if repo.is_ancestor(&local, &tip)? => {
            let st = repo.status()?;
            let on_branch = st.branch.as_deref() == Some(clean_branch);
            let dirty = !st.staged.is_empty() || !st.modified.is_empty() || !st.deleted.is_empty();
            if on_branch && dirty {
                return Err(TalosError::InvalidOperation(
                    "working tree has uncommitted changes; commit or clean before pulling".into(),
                ));
            }
            repo.set_branch_ref(clean_branch, &tip)?;
            if on_branch {
                repo.checkout(clean_branch, lazy, true)?;
            }
        }
        Some(local) if repo.is_ancestor(&tip, &local)? => {
            // Local branch is already ahead of remote; keep local ref untouched.
        }
        Some(_) => {
            return Err(TalosError::InvalidOperation(format!(
                "local branch '{clean_branch}' and '{remote_name}/{clean_branch}' have diverged; run `talos merge {remote_name}/{clean_branch}`"
            )));
        }
    }

    Ok(SyncReport {
        direction: "pull".into(),
        remote: remote_name.into(),
        branch: clean_branch.into(),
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
