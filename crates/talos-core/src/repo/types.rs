use super::*;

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
    pub tracking: Option<BranchTracking>,
    pub branch: Option<String>,
    pub head_snapshot: Option<Hash>,
    pub offline: bool,
    pub staged: Vec<StagingRow>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    pub untracked: Vec<String>,
    pub lazy_unhydrated: Vec<String>,
    #[serde(default)]
    pub sparse_excluded: Vec<String>,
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
