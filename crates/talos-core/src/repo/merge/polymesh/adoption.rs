//! Whole-group side selection and validated manual or external directory mesh adoption.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use chrono::Utc;

use crate::cas::Hash;
use crate::error::{Result, TalosError};
use crate::index::MeshDecisionRow;
use crate::objects::Hydration;
use crate::polymesh::regions::RegionChoice;
use crate::polymesh::revision::EditCounts;
use crate::polymesh::validation::{validate_mesh, CheckStatus};
use crate::polymesh::view::SemanticMeshView;
use crate::repo::merge::polymesh::candidate::{
    CandidateDescriptor, CandidateOutputEntry, GroupEvidenceSideFile, MeshGroupSummary,
    MeshMergeReport, MeshOperationMetadata,
};
use crate::repo::merge::polymesh::policy::{GroupDecision, MeshOutcome};
use crate::repo::merge::polymesh::resolution::parse_choice;
use crate::repo::TalosRepo;

impl TalosRepo {
    /// Explicitly select an entire side (`ours`, `theirs`, or `base`) for one mesh group.
    pub fn resolve_mesh_whole_group(
        &self,
        group_key: &str,
        side: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<MeshMergeReport> {
        let parsed = parse_choice(side)?;
        self.transition(|_| {
            let mut op = self.require_active_mesh_op(None)?;
            if self.check_idempotent_request(
                &op,
                request_id,
                "approve_candidate",
                group_key,
                None,
                &serde_json::json!({"whole_mesh":side}),
            )? {
                return self.build_mesh_merge_report(&op);
            }
            Self::verify_generation(&op, expected_generation)?;
            self.verify_mesh_operation_fresh(&op)?;
            let group = self.require_mesh_group(&op.operation_id, group_key)?;
            let reasons: Vec<String> = serde_json::from_str(&group.reason_codes_json)?;
            if group.outcome == "regeneration_required"
                || (group.outcome == "blocked"
                    && !reasons.iter().any(|r| r == "check_mesh_required"))
                || matches!(group.origin.as_str(), "generated" | "hybrid")
            {
                return Err(TalosError::MergeConflict(
                    "whole-mesh choice cannot bypass generated input or coupled mesh checks".into(),
                ));
            }
            let base_entries = self.entries(op.base_snapshot)?;
            let ours_entries = self.mesh_ours_entries(&op)?;
            let theirs_entries = self.entries(op.theirs_snapshot)?;
            let discovery =
                self.discover_mesh_groups(&base_entries, &ours_entries, &theirs_entries)?;
            let disc_group = discovery
                .groups
                .iter()
                .find(|g| g.dir_path == group_key)
                .ok_or_else(|| {
                    TalosError::InvalidOperation(format!("missing group '{group_key}'"))
                })?;
            let chosen_map = match parsed {
                RegionChoice::Ours => &disc_group.ours_entries,
                RegionChoice::Theirs => &disc_group.theirs_entries,
                RegionChoice::Base => &disc_group.base_entries,
            };
            let mut outputs = Vec::new();
            for path in &disc_group.all_paths {
                if let Some(entry) = chosen_map.get(path) {
                    let art = self.get_artifact(&entry.artifact_id)?;
                    outputs.push(CandidateOutputEntry {
                        path: path.clone(),
                        artifact_id: Some(entry.artifact_id),
                        content_hash: Some(art.content_hash),
                        size: Some(art.size_bytes),
                        mode: Some(entry.mode.clone()),
                        hydration: Some(entry.hydration),
                        deleted: false,
                    });
                } else {
                    outputs.push(CandidateOutputEntry {
                        path: path.clone(),
                        artifact_id: None,
                        content_hash: None,
                        size: None,
                        mode: None,
                        hydration: None,
                        deleted: true,
                    });
                }
            }
            let next_comp_gen = group.comparison_generation + 1;
            op.operation_generation += 1;
            op.updated_at = Utc::now().to_rfc3339();
            let who = actor
                .map(str::to_string)
                .unwrap_or_else(|| self.effective_author());
            let side_file = GroupEvidenceSideFile {
                group_key: group_key.to_string(),
                regions: Vec::new(),
                validation: None,
                stale_inputs: Vec::new(),
                recipe_profile: None,
                notes: vec![format!("explicit whole-mesh selection: {side}")],
            };
            let (side_name, side_digest) = self.write_evidence_side_file(
                &op.operation_id,
                group_key,
                next_comp_gen,
                &side_file,
            )?;
            let descriptor = CandidateDescriptor {
                format_version: 1,
                operation_id: op.operation_id.clone(),
                operation_kind: op.kind.clone(),
                group_key: group_key.to_string(),
                comparison_generation: next_comp_gen,
                is_draft: false,
                base_digest: group.base_digest,
                ours_digest: group.ours_digest,
                theirs_digest: group.theirs_digest,
                policy_digest: op.policy_digest,
                origin: group.origin.clone(),
                identity_kind: "whole_mesh".into(),
                ours_change: group.ours_change.clone(),
                theirs_change: group.theirs_change.clone(),
                counts: EditCounts::default(),
                region_choices: BTreeMap::new(),
                outputs,
                in_place: false,
                bound_dependencies: serde_json::from_str(&group.dependencies_json)?,
                validation_digest: None,
                mandatory_status: Some("not_applicable".into()),
                carry_derivation_id: None,
                evidence_side_file: Some(side_name),
                evidence_side_digest: Some(side_digest),
            };
            let cid = self.store_candidate_descriptor(&op, &descriptor, group.active_draft_id)?;
            let summary = MeshGroupSummary {
                path: group_key.to_string(),
                comparison_generation: next_comp_gen,
                origin: group.origin.clone(),
                change_kinds: [group.ours_change.clone(), group.theirs_change.clone()],
                identity: "whole_mesh".into(),
                outcome: "possible_auto_merge".into(),
                reason_codes: vec![format!("whole_mesh_{side}")],
                candidate_id: Some(cid),
                draft_id: None,
                approved: true,
                counts: EditCounts::default(),
                region_count: 0,
                validation: serde_json::json!({ "mandatory": "not_applicable" }),
                stale_inputs: Vec::new(),
                recipe_profile: None,
                next_actions: vec!["continue".into(), "abort".into()],
            };
            let mut updated = group;
            updated.comparison_generation = next_comp_gen;
            updated.active_draft_id = None;
            updated.active_candidate_id = Some(cid);
            updated.outcome = "possible_auto_merge".into();
            updated.group_json = serde_json::to_string(&summary)?;
            self.index.upsert_mesh_group(&updated)?;
            self.index.append_mesh_decision(&MeshDecisionRow {
                id: 0,
                workspace_id: op.workspace_id,
                operation_id: op.operation_id.clone(),
                group_key: group_key.to_string(),
                operation_generation: op.operation_generation,
                comparison_generation: next_comp_gen,
                region_id: None,
                action: "approve_candidate".into(),
                candidate_or_draft_id: Some(cid),
                request_id: request_id.map(str::to_string),
                actor: who,
                payload_json: serde_json::json!({ "whole_mesh": side }).to_string(),
                created_at: Utc::now().to_rfc3339(),
            })?;
            op.phase = self.recompute_operation_phase(&op.operation_id)?;
            self.index.upsert_mesh_operation(&op)?;
            self.build_mesh_merge_report(&op)
        })
    }

    /// Adopt a complete validated mesh directory (from `--from-dir` or `--manual` in-place workspace).
    pub fn adopt_mesh_result(
        &self,
        group_key: &str,
        from_dir: Option<&Path>,
        expected_generation: Option<i64>,
        actor: Option<&str>,
    ) -> Result<MeshMergeReport> {
        self.transition(|_| {
            let mut op = self.require_active_mesh_op(expected_generation)?;
            self.verify_mesh_operation_fresh(&op)?;
            let group = self.require_mesh_group(&op.operation_id, group_key)?;
            if self.config.merge.mesh.require_check_mesh
                || group.reason_codes_json.contains("coupled_mesh")
            {
                return Err(TalosError::MergeConflict(
                    "replacement needs joint validation or a trusted checkMesh report".into(),
                ));
            }
            let deps: BTreeMap<String, Option<Hash>> =
                serde_json::from_str(&group.dependencies_json)?;
            self.check_mesh_inputs(&deps, &self.staged_entries()?)?;
            let source_dir = match from_dir {
                Some(d) => d.to_path_buf(),
                None => self.checked_file(group_key)?,
            };
            if !source_dir.is_dir() {
                return Err(TalosError::InvalidOperation(format!(
                    "mesh replacement directory '{}' does not exist",
                    source_dir.display()
                )));
            }
            let snapshot = tempfile::tempdir_in(&self.talos_dir)?;
            let ignore = crate::repo::ignore::IgnoreMatcher::load(&self.root)?;
            let meta: MeshOperationMetadata = serde_json::from_str(&op.metadata_json)?;
            for item in walkdir::WalkDir::new(&source_dir) {
                let item = item.map_err(std::io::Error::other)?;
                if item.file_type().is_dir() {
                    continue;
                }
                if !item.file_type().is_file() {
                    return Err(TalosError::InvalidOperation(
                        "only regular files allowed in a mesh replacement".into(),
                    ));
                }
                let sub = item
                    .path()
                    .strip_prefix(&source_dir)
                    .map_err(|e| TalosError::InvalidOperation(e.to_string()))?;
                let name = sub
                    .to_str()
                    .ok_or_else(|| TalosError::InvalidOperation("non-UTF8 mesh path".into()))?;
                let rel = format!(
                    "{group_key}/{}",
                    name.replace(std::path::MAIN_SEPARATOR, "/")
                );
                if self.normalize_rel_path(&rel)? != rel
                    || rel.contains('\\')
                    || rel.split('/').any(crate::repo::ignore::reserved)
                {
                    return Err(TalosError::InvalidOperation(format!(
                        "unsafe mesh member '{rel}'"
                    )));
                }
                if !meta.pre_entries.contains_key(&rel) && ignore.is_ignored(&rel) {
                    continue;
                }
                let dest = snapshot.path().join(sub);
                fs::create_dir_all(dest.parent().unwrap())?;
                fs::copy(item.path(), &dest)?;
            }
            let source_dir = snapshot.path();
            let view = SemanticMeshView::open(source_dir).map_err(|e| {
                TalosError::InvalidOperation(format!("replacement mesh failed strict open: {e}"))
            })?;
            let validation = validate_mesh(&view, None, None);
            if validation.mandatory_status != CheckStatus::Pass {
                return Err(TalosError::InvalidOperation(format!(
                    "replacement mesh failed mandatory validation ({:?})",
                    validation.mandatory_status
                )));
            }

            let mut outputs = Vec::new();
            let mut seen_rel = BTreeSet::new();
            let codec_cfg = self.config.mesh_codec_config();
            for entry in walkdir::WalkDir::new(source_dir) {
                let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
                if entry.file_type().is_symlink() {
                    return Err(TalosError::InvalidOperation(
                        "refusing symbolic link in adopted mesh directory".into(),
                    ));
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let sub = entry
                    .path()
                    .strip_prefix(source_dir)
                    .map_err(|e| TalosError::InvalidOperation(e.to_string()))?;
                let sub_posix = sub.to_string_lossy().replace('\\', "/");
                let rel = format!("{group_key}/{sub_posix}");
                seen_rel.insert(rel.clone());
                let bytes = fs::read(entry.path())?;
                let (aid, art, _, _) =
                    self.ingest_bytes_with_policy(&rel, &bytes, &codec_cfg, false)?;
                let hydration = if art.size_bytes >= self.config.repo.lazy_threshold_bytes {
                    Hydration::Lazy
                } else {
                    Hydration::Eager
                };
                outputs.push(CandidateOutputEntry {
                    path: rel,
                    artifact_id: Some(aid),
                    content_hash: Some(art.content_hash),
                    size: Some(art.size_bytes),
                    mode: Some(
                        crate::repo::workspace::file_mode::mode(&fs::metadata(entry.path())?)?
                            .into(),
                    ),
                    hydration: Some(hydration),
                    deleted: false,
                });
            }
            for old_path in &meta.consumed_mesh_paths {
                if old_path.starts_with(&format!("{group_key}/")) && !seen_rel.contains(old_path) {
                    outputs.push(CandidateOutputEntry {
                        path: old_path.clone(),
                        artifact_id: None,
                        content_hash: None,
                        size: None,
                        mode: None,
                        hydration: None,
                        deleted: true,
                    });
                }
            }
            outputs.sort_by(|a, b| a.path.cmp(&b.path));

            let next_comp_gen = group.comparison_generation + 1;
            op.operation_generation += 1;
            op.updated_at = Utc::now().to_rfc3339();
            let side = GroupEvidenceSideFile {
                group_key: group_key.to_string(),
                regions: Vec::new(),
                validation: Some(validation.clone()),
                stale_inputs: Vec::new(),
                recipe_profile: None,
                notes: vec![format!(
                    "adopted validated mesh replacement ({})",
                    if from_dir.is_some() {
                        "from_dir"
                    } else {
                        "manual"
                    }
                )],
            };
            let (side_name, side_digest) =
                self.write_evidence_side_file(&op.operation_id, group_key, next_comp_gen, &side)?;
            let descriptor = CandidateDescriptor {
                format_version: 1,
                operation_id: op.operation_id.clone(),
                operation_kind: op.kind.clone(),
                group_key: group_key.to_string(),
                comparison_generation: next_comp_gen,
                is_draft: false,
                base_digest: group.base_digest,
                ours_digest: group.ours_digest,
                theirs_digest: group.theirs_digest,
                policy_digest: op.policy_digest,
                origin: group.origin.clone(),
                identity_kind: "manual_adoption".into(),
                ours_change: group.ours_change.clone(),
                theirs_change: group.theirs_change.clone(),
                counts: EditCounts::default(),
                region_choices: BTreeMap::new(),
                outputs,
                in_place: from_dir.is_none(),
                bound_dependencies: deps,
                validation_digest: Some(validation.report_digest),
                mandatory_status: Some("pass".into()),
                carry_derivation_id: None,
                evidence_side_file: Some(side_name),
                evidence_side_digest: Some(side_digest),
            };
            let cid = self.store_candidate_descriptor(&op, &descriptor, group.active_draft_id)?;
            let decision = GroupDecision {
                outcome: MeshOutcome::PossibleAutoMerge,
                reason_codes: vec!["manual_adoption".into()],
                approval_required: true,
                next_actions: vec!["preview".into(), "accept_auto".into(), "abort".into()],
            };
            let summary = MeshGroupSummary {
                path: group_key.to_string(),
                comparison_generation: next_comp_gen,
                origin: group.origin.clone(),
                change_kinds: [group.ours_change.clone(), group.theirs_change.clone()],
                identity: "manual_adoption".into(),
                outcome: decision.outcome.as_str().into(),
                reason_codes: decision.reason_codes,
                candidate_id: Some(cid),
                draft_id: None,
                approved: false,
                counts: EditCounts::default(),
                region_count: 0,
                validation: serde_json::json!({
                    "mandatory": validation.mandatory_status,
                    "report_digest": validation.report_digest,
                    "quality": validation.quality,
                }),
                stale_inputs: Vec::new(),
                recipe_profile: None,
                next_actions: decision.next_actions,
            };
            let mut updated = group;
            updated.comparison_generation = next_comp_gen;
            updated.active_draft_id = None;
            updated.active_candidate_id = Some(cid);
            updated.outcome = "possible_auto_merge".into();
            updated.group_json = serde_json::to_string(&summary)?;
            self.index.upsert_mesh_group(&updated)?;
            self.index.append_mesh_decision(&MeshDecisionRow {
                id: 0,
                workspace_id: op.workspace_id,
                operation_id: op.operation_id.clone(),
                group_key: group_key.to_string(),
                operation_generation: op.operation_generation,
                comparison_generation: next_comp_gen,
                region_id: None,
                action: if from_dir.is_some() {
                    "import_dir".into()
                } else {
                    "manual_adopt".into()
                },
                candidate_or_draft_id: Some(cid),
                request_id: None,
                actor: actor
                    .map(str::to_string)
                    .unwrap_or_else(|| self.effective_author()),
                payload_json: serde_json::json!({ "from_dir": from_dir.is_some() }).to_string(),
                created_at: Utc::now().to_rfc3339(),
            })?;
            op.phase = self.recompute_operation_phase(&op.operation_id)?;
            self.index.upsert_mesh_operation(&op)?;
            self.build_mesh_merge_report(&op)
        })
    }
}
