use std::collections::{BTreeMap, BTreeSet};

use super::candidate::{CandidateDescriptor, MeshOperationMetadata};
use crate::cas::{serialize_canonical, Hash};
use crate::error::{Result, TalosError};
use crate::index::{MeshGroupRow, MeshOperationRow};
use crate::objects::TreeEntry;
use crate::polymesh::validation::CheckStatus;
use crate::repo::{config::RepoConfig, TalosRepo, CONFIG_FILE};

impl TalosRepo {
    pub(super) fn mesh_ours_entries(
        &self,
        op: &MeshOperationRow,
    ) -> Result<BTreeMap<String, TreeEntry>> {
        let mut entries = self.entries(op.ours_snapshot)?;
        let meta: MeshOperationMetadata = serde_json::from_str(&op.metadata_json)?;
        for (path, original) in meta.pre_entries {
            match original {
                Some(entry) => {
                    entries.insert(path, entry);
                }
                None => {
                    entries.remove(&path);
                }
            }
        }
        Ok(entries)
    }

    pub(super) fn check_live_mesh_policy(&self) -> Result<()> {
        let current = RepoConfig::load(&self.common_dir.join(CONFIG_FILE))?;
        if current.merge.mesh != self.config.merge.mesh {
            return Err(TalosError::InvalidOperation(
                "stale_candidate: repository mesh policy changed; reopen the repository".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn verified_mesh_candidate(
        &self,
        op: &MeshOperationRow,
        group: &MeshGroupRow,
        cid: Hash,
    ) -> Result<CandidateDescriptor> {
        let (desc, evidence) = self.load_group_side_evidence(&op.operation_id, cid)?;
        let invalid = || {
            TalosError::InvalidOperation(format!(
                "integrity_error: candidate {cid} does not match its comparison and evidence"
            ))
        };
        let evidence = evidence.ok_or_else(invalid)?;
        if group.active_candidate_id != Some(cid)
            || !matches!(
                group.outcome.as_str(),
                "possible_auto_merge" | "auto_merged"
            )
            || desc.is_draft
            || desc.operation_id != op.operation_id
            || desc.policy_digest != op.policy_digest
            || desc.group_key != group.group_key
            || desc.comparison_generation != group.comparison_generation
            || serialize_canonical(&desc)?.0 != cid
            || evidence.group_key != group.group_key
            || desc.validation_digest != evidence.validation.as_ref().map(|v| v.report_digest)
        {
            return Err(invalid());
        }
        match evidence.validation {
            Some(v)
                if v.mandatory_status == CheckStatus::Pass
                    && desc.mandatory_status.as_deref() == Some("pass")
                    && !self.config.merge.mesh.require_check_mesh => {}
            None if desc.identity_kind == "whole_mesh" || group.outcome == "auto_merged" => {}
            _ => return Err(invalid()),
        }
        Ok(desc)
    }

    pub(super) fn verify_group_inventory(
        &self,
        entries: &BTreeMap<String, TreeEntry>,
        desc: &CandidateDescriptor,
    ) -> Result<()> {
        let prefix = format!("{}/", desc.group_key);
        let expected: BTreeSet<_> = desc
            .outputs
            .iter()
            .filter(|o| !o.deleted)
            .map(|o| o.path.as_str())
            .collect();
        for path in entries.keys().filter(|p| p.starts_with(&prefix)) {
            if !expected.contains(path.as_str()) {
                return Err(TalosError::MergeConflict(format!(
                    "staged mesh contains unapproved member '{path}'"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn check_mesh_inputs(
        &self,
        dependencies: &BTreeMap<String, Option<Hash>>,
        entries: &BTreeMap<String, TreeEntry>,
    ) -> Result<()> {
        for (path, expected) in dependencies {
            if self.normalize_rel_path(path)? != *path
                || path.split('/').any(crate::repo::ignore::reserved)
                || path == "talos-mesh-export-manifest.json"
                || self.index.get_conflict(path)?.is_some()
                || entries.get(path).map(|e| e.artifact_id) != *expected
                || expected.is_none()
            {
                return Err(TalosError::MergeConflict(format!(
                    "stale_candidate: resolve missing or changed generation input '{path}' and revalidate"
                )));
            }
        }
        Ok(())
    }

    pub(in crate::repo) fn check_mesh_abort(
        &self,
        op: &MeshOperationRow,
    ) -> Result<MeshOperationMetadata> {
        let meta: MeshOperationMetadata = serde_json::from_str(&op.metadata_json)?;
        let paths = meta.pre_fingerprints.keys().cloned().collect();
        let live = self.capture_workspace_fingerprints(&paths)?;
        for (path, pre) in &meta.pre_fingerprints {
            if live.get(path) == Some(pre)
                || live.get(path) == meta.operation_fingerprints.get(path)
            {
                continue;
            }
            return Err(TalosError::InvalidOperation(format!(
                "local_edits: refusing to overwrite independent edits at '{path}' during abort; move or adopt them first"
            )));
        }
        Ok(meta)
    }
}
