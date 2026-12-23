//! Immutable candidate descriptors, private side-file persistence, and v2 merge report types.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::cas::durability::{self, checkpoint, Event};
use crate::cas::{atomic_write, serialize_canonical, Hash};
use crate::error::{Result, TalosError};
use crate::index::{MeshCandidateRow, MeshGroupRow, MeshOperationRow};
use crate::objects::{ConflictRecord, Hydration, TreeEntry};
use crate::polymesh::regions::{MergeRegion, RegionChoice};
use crate::polymesh::revision::EditCounts;
use crate::polymesh::validation::ValidationReport;
use crate::repo::{Confirmation, Scope, TalosRepo};

/// Exact output file or deletion entry bound inside an immutable candidate descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateOutputEntry {
    pub path: String,
    pub artifact_id: Option<Hash>,
    pub content_hash: Option<Hash>,
    pub size: Option<u64>,
    pub mode: Option<String>,
    pub hydration: Option<Hydration>,
    pub deleted: bool,
}

/// Canonical immutable descriptor hashed to produce `candidate_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateDescriptor {
    pub format_version: u32,
    pub operation_id: String,
    pub operation_kind: String,
    pub group_key: String,
    pub comparison_generation: i64,
    pub is_draft: bool,
    pub base_digest: Option<Hash>,
    pub ours_digest: Option<Hash>,
    pub theirs_digest: Option<Hash>,
    pub policy_digest: Hash,
    pub origin: String,
    pub identity_kind: String,
    pub ours_change: String,
    pub theirs_change: String,
    pub counts: EditCounts,
    pub region_choices: BTreeMap<String, RegionChoice>,
    pub outputs: Vec<CandidateOutputEntry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    pub bound_dependencies: BTreeMap<String, Option<Hash>>,
    pub validation_digest: Option<Hash>,
    pub mandatory_status: Option<String>,
    pub carry_derivation_id: Option<Hash>,
    pub evidence_side_file: Option<String>,
    pub evidence_side_digest: Option<Hash>,
}

/// Private side-file payload storing full region lists and validation witnesses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupEvidenceSideFile {
    pub group_key: String,
    pub regions: Vec<MergeRegion>,
    pub validation: Option<ValidationReport>,
    pub stale_inputs: Vec<String>,
    pub recipe_profile: Option<String>,
    pub notes: Vec<String>,
}

/// Summary of one mesh group included in the v2 merge report envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshGroupSummary {
    pub path: String,
    pub comparison_generation: i64,
    pub origin: String,
    pub change_kinds: [String; 2],
    pub identity: String,
    pub outcome: String,
    pub reason_codes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate_id: Option<Hash>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<Hash>,
    pub approved: bool,
    pub counts: EditCounts,
    pub region_count: usize,
    pub validation: serde_json::Value,
    #[serde(default)]
    pub stale_inputs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_profile: Option<String>,
    pub next_actions: Vec<String>,
}

/// Structured pending or completed mesh merge report embedded in v2 responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshMergeReport {
    pub operation_id: String,
    pub kind: String,
    pub generation: i64,
    pub phase: String,
    pub base: Option<Hash>,
    pub ours: Option<Hash>,
    pub theirs: Option<Hash>,
    pub target_ref: Option<String>,
    pub source_ref: Option<String>,
    pub policy_digest: Hash,
    pub groups: Vec<MeshGroupSummary>,
}

/// Version 2 merge envelope preserving legacy fields while adding `mesh_merge`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeReportV2 {
    pub schema_version: u32,
    pub status: String,
    pub snapshot_id: Option<Hash>,
    pub pending: bool,
    pub published_snapshot: Option<Hash>,
    pub merged_paths: Vec<String>,
    pub conflicts: Vec<ConflictRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh_merge: Option<MeshMergeReport>,
}

/// Paginated region list response for CLI and Workbench review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshRegionsPage {
    pub operation_id: String,
    pub generation: i64,
    pub group_key: String,
    pub candidate_or_draft_id: Option<Hash>,
    pub total: usize,
    pub next_cursor: Option<usize>,
    pub regions: Vec<MergeRegion>,
}

/// Bounded triangulated 3D preview payload for an OpenFOAM mesh revision or candidate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshPreviewPayload {
    pub group_key: String,
    pub side: String,
    pub candidate_id: Option<Hash>,
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    pub face_source_ids: Vec<u32>,
    pub face_region_indices: Vec<i32>,
    pub region_sources: Vec<u8>,
    pub exact_face_count: usize,
    pub displayed_face_count: usize,
    pub exact_triangle_count: usize,
    pub displayed_triangle_count: usize,
    pub truncated: bool,
    pub bounds: [[f64; 3]; 2],
}

/// Result returned when exporting merged source inputs for offline regeneration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportedMeshInputs {
    pub operation_id: String,
    pub generation: i64,
    pub group_key: String,
    pub destination: String,
    pub manifest_path: String,
    pub exported_files: Vec<String>,
    pub recipe_profile: Option<String>,
    pub recipe_digest: Hash,
}

/// Serialized per-operation recovery metadata persisted inside `mesh_operations.metadata_json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MeshOperationMetadata {
    pub squash: bool,
    pub strategy: String,
    pub source_rev: String,
    pub lazy: Vec<String>,
    pub sparse: Vec<String>,
    pub pre_fingerprints: BTreeMap<String, Option<Hash>>,
    #[serde(default)]
    pub operation_fingerprints: BTreeMap<String, Option<Hash>>,
    pub pre_entries: BTreeMap<String, Option<TreeEntry>>,
    pub ordinary_merged_paths: Vec<String>,
    pub consumed_mesh_paths: Vec<String>,
    pub region_choices: BTreeMap<String, BTreeMap<String, RegionChoice>>,
}

impl TalosRepo {
    pub(crate) fn mesh_merge_side_dir(&self, operation_id: &str) -> PathBuf {
        self.talos_dir.join("mesh-merges").join(operation_id)
    }

    pub(crate) fn write_evidence_side_file(
        &self,
        operation_id: &str,
        group_key: &str,
        comparison_generation: i64,
        evidence: &GroupEvidenceSideFile,
    ) -> Result<(String, Hash)> {
        let dir = self.mesh_merge_side_dir(operation_id);
        durability::create_dir_all_durable(&self.talos_dir, &dir)?;
        let (digest, encoded) = serialize_canonical(evidence)?;
        let safe_group = Hash::of_bytes(group_key.as_bytes()).to_hex();
        let rel_name = format!(
            "ev-{}-g{}-{}.json",
            &safe_group[..12],
            comparison_generation,
            &digest.to_hex()[..12]
        );
        let full = dir.join(&rel_name);
        atomic_write(&full, &encoded)?;
        durability::sync_parent_chain(&full, &self.talos_dir)?;
        checkpoint(Event::EvidenceStored, &full)?;
        Ok((rel_name, digest))
    }

    pub(crate) fn read_evidence_side_file(
        &self,
        operation_id: &str,
        rel_name: &str,
        expected_digest: Hash,
    ) -> Result<GroupEvidenceSideFile> {
        if rel_name.contains('/') || rel_name.contains('\\') || rel_name.contains("..") {
            return Err(TalosError::InvalidOperation(
                "unsafe mesh evidence side-file path".into(),
            ));
        }
        let full = self.mesh_merge_side_dir(operation_id).join(rel_name);
        let bytes = fs::read(&full).map_err(|err| {
            TalosError::InvalidOperation(format!(
                "missing mesh merge evidence side file '{rel_name}': {err}"
            ))
        })?;
        let actual = Hash::of_bytes(&bytes);
        if actual != expected_digest {
            return Err(TalosError::InvalidOperation(format!(
                "integrity_error: mesh merge evidence '{rel_name}' digest mismatch"
            )));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub(crate) fn store_candidate_descriptor(
        &self,
        op: &MeshOperationRow,
        descriptor: &CandidateDescriptor,
        parent_draft_id: Option<Hash>,
    ) -> Result<Hash> {
        let (candidate_id, canonical_bytes) = serialize_canonical(descriptor)?;
        let descriptor_json = String::from_utf8(canonical_bytes)
            .map_err(|err| TalosError::InvalidOperation(err.to_string()))?;
        let row = MeshCandidateRow {
            workspace_id: op.workspace_id,
            operation_id: op.operation_id.clone(),
            candidate_id,
            group_key: descriptor.group_key.clone(),
            comparison_generation: descriptor.comparison_generation,
            is_draft: descriptor.is_draft,
            format_version: i64::from(descriptor.format_version),
            descriptor_json,
            validation_digest: descriptor.validation_digest,
            parent_draft_id,
            creation_generation: op.operation_generation,
            created_at: Utc::now().to_rfc3339(),
        };
        let mut graph = Confirmation::new(self, Scope::Local)?;
        for output in &descriptor.outputs {
            if let Some(id) = output.artifact_id {
                graph.artifact(&id, output.hydration.unwrap_or(Hydration::Eager))?;
            }
        }
        if let Some(id) = descriptor.carry_derivation_id {
            graph.derivation(&id)?;
        }
        graph.finish()?;
        self.index.insert_mesh_candidate(&row)?;
        for output in &descriptor.outputs {
            if let Some(aid) = output.artifact_id {
                self.index
                    .add_mesh_root(&op.operation_id, "artifact", &aid)?;
            }
        }
        if let Some(did) = descriptor.carry_derivation_id {
            self.index
                .add_mesh_root(&op.operation_id, "derivation", &did)?;
        }
        Ok(candidate_id)
    }

    pub(crate) fn build_mesh_merge_report(&self, op: &MeshOperationRow) -> Result<MeshMergeReport> {
        let groups = self.index.list_mesh_groups(&op.operation_id)?;
        let decisions = self.index.list_mesh_decisions(&op.operation_id)?;
        let mut summaries = Vec::with_capacity(groups.len());
        for g in groups {
            let mut summary: MeshGroupSummary = serde_json::from_str(&g.group_json)?;
            let approved = g.active_candidate_id.is_some_and(|cid| {
                decisions.iter().any(|d| {
                    d.group_key == g.group_key
                        && d.comparison_generation == g.comparison_generation
                        && d.action == "approve_candidate"
                        && d.candidate_or_draft_id == Some(cid)
                })
            });
            summary.approved = approved || g.outcome == "auto_merged";
            summaries.push(summary);
        }
        Ok(MeshMergeReport {
            operation_id: op.operation_id.clone(),
            kind: op.kind.clone(),
            generation: op.operation_generation,
            phase: op.phase.clone(),
            base: op.base_snapshot,
            ours: op.ours_snapshot,
            theirs: op.theirs_snapshot,
            target_ref: op.target_ref.clone(),
            source_ref: op.source_ref.clone(),
            policy_digest: op.policy_digest,
            groups: summaries,
        })
    }

    pub(crate) fn cleanup_mesh_side_dir(&self, operation_id: &str) {
        let dir = self.mesh_merge_side_dir(operation_id);
        let _ = fs::remove_dir_all(dir);
    }

    pub(crate) fn is_group_ready(&self, op_id: &str, group: &MeshGroupRow) -> Result<bool> {
        if group.outcome == "auto_merged" {
            return Ok(true);
        }
        let Some(cid) = group.active_candidate_id else {
            return Ok(false);
        };
        let decisions = self.index.list_mesh_decisions(op_id)?;
        Ok(decisions.iter().any(|d| {
            d.group_key == group.group_key
                && d.comparison_generation == group.comparison_generation
                && d.action == "approve_candidate"
                && d.candidate_or_draft_id == Some(cid)
        }))
    }
}
