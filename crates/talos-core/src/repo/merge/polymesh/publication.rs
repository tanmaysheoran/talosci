//! Freshness verification, atomic group application, commit guards, and safe abort for mesh merges.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use chrono::Utc;

use crate::cas::{ChunkSource, Hash};
use crate::error::{Result, TalosError};
use crate::index::{MeshGroupRow, MeshOperationRow};
use crate::objects::{Hydration, TreeEntry};
use crate::repo::merge::polymesh::candidate::{
    CandidateDescriptor, CandidateOutputEntry, GroupEvidenceSideFile, MeshGroupSummary,
};
use crate::repo::merge::polymesh::plan::PlannedMeshGroup;
use crate::repo::workspace::{file_mode, Workspace};
use crate::repo::TalosRepo;

impl TalosRepo {
    /// Capture live file fingerprints (or absence) before an operation modifies workspace state.
    pub(crate) fn capture_workspace_fingerprints(
        &self,
        paths: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Option<Hash>>> {
        let mut out = BTreeMap::new();
        for path in paths {
            let abs = self.checked_leaf(path)?;
            if !file_mode::present(&abs)? {
                out.insert(path.clone(), None);
                continue;
            }
            let meta = fs::symlink_metadata(&abs)?;
            if meta.is_dir() {
                return Err(TalosError::InvalidOperation(format!(
                    "path collision at '{path}'"
                )));
            }
            let mode = file_mode::mode(&meta)?;
            let hash = file_mode::content_hash(&abs, mode)?;
            out.insert(path.clone(), Some(file_mode::fingerprint(hash, mode)));
        }
        Ok(out)
    }

    /// Persist a planned group's immutable candidate/draft, side file, and database row.
    pub(crate) fn persist_planned_group(
        &self,
        op: &MeshOperationRow,
        planned: &PlannedMeshGroup,
        comparison_generation: i64,
        region_choices: &BTreeMap<String, crate::polymesh::regions::RegionChoice>,
        parent_draft_id: Option<Hash>,
    ) -> Result<MeshGroupRow> {
        let side = GroupEvidenceSideFile {
            group_key: planned.group_key.clone(),
            regions: planned
                .regions
                .iter()
                .cloned()
                .map(|mut region| {
                    region.resolution = region_choices.get(&region.region_id).copied();
                    region
                })
                .collect(),
            validation: planned.validation.clone(),
            stale_inputs: planned.stale_inputs.clone(),
            recipe_profile: planned.recipe_profile.clone(),
            notes: planned.notes.clone(),
        };
        let (side_name, side_digest) = self.write_evidence_side_file(
            &op.operation_id,
            &planned.group_key,
            comparison_generation,
            &side,
        )?;
        let validation_digest = planned.validation.as_ref().map(|v| v.report_digest);
        let mandatory_status = planned
            .validation
            .as_ref()
            .map(|v| format!("{:?}", v.mandatory_status).to_lowercase());
        let descriptor = CandidateDescriptor {
            format_version: 1,
            operation_id: op.operation_id.clone(),
            operation_kind: op.kind.clone(),
            group_key: planned.group_key.clone(),
            comparison_generation,
            is_draft: planned.is_draft,
            base_digest: planned.base_digest,
            ours_digest: planned.ours_digest,
            theirs_digest: planned.theirs_digest,
            policy_digest: op.policy_digest,
            origin: serde_json::to_value(planned.origin)?
                .as_str()
                .unwrap_or("unknown")
                .to_string(),
            identity_kind: serde_json::to_value(planned.identity)?
                .as_str()
                .unwrap_or("unsupported")
                .to_string(),
            ours_change: serde_json::to_value(planned.ours_change)?
                .as_str()
                .unwrap_or("unsupported")
                .to_string(),
            theirs_change: serde_json::to_value(planned.theirs_change)?
                .as_str()
                .unwrap_or("unsupported")
                .to_string(),
            counts: planned.counts,
            region_choices: region_choices.clone(),
            outputs: planned.outputs.clone(),
            in_place: false,
            bound_dependencies: planned.bound_dependencies.clone(),
            validation_digest,
            mandatory_status: mandatory_status.clone(),
            carry_derivation_id: planned.carry_derivation_id,
            evidence_side_file: Some(side_name),
            evidence_side_digest: Some(side_digest),
        };
        let id = self.store_candidate_descriptor(op, &descriptor, parent_draft_id)?;
        let (active_draft_id, active_candidate_id) = if planned.is_draft {
            (Some(id), None)
        } else {
            (None, Some(id))
        };
        let validation_json = match &planned.validation {
            Some(v) => serde_json::json!({
                "mandatory": v.mandatory_status,
                "report_digest": v.report_digest,
                "quality": v.quality,
                "witness_count": v.witnesses.len(),
            }),
            None => serde_json::json!({ "mandatory": "not_applicable" }),
        };
        let summary = MeshGroupSummary {
            path: planned.group_key.clone(),
            comparison_generation,
            origin: descriptor.origin.clone(),
            change_kinds: [
                descriptor.ours_change.clone(),
                descriptor.theirs_change.clone(),
            ],
            identity: descriptor.identity_kind.clone(),
            outcome: planned.decision.outcome.as_str().to_string(),
            reason_codes: planned.decision.reason_codes.clone(),
            candidate_id: active_candidate_id,
            draft_id: active_draft_id,
            approved: planned.decision.outcome.as_str() == "auto_merged",
            counts: planned.counts,
            region_count: planned.regions.len(),
            validation: validation_json,
            stale_inputs: planned.stale_inputs.clone(),
            recipe_profile: planned.recipe_profile.clone(),
            next_actions: planned.decision.next_actions.clone(),
        };
        let row = MeshGroupRow {
            workspace_id: op.workspace_id,
            operation_id: op.operation_id.clone(),
            group_key: planned.group_key.clone(),
            comparison_generation,
            base_digest: planned.base_digest,
            ours_digest: planned.ours_digest,
            theirs_digest: planned.theirs_digest,
            origin: descriptor.origin,
            ours_change: descriptor.ours_change,
            theirs_change: descriptor.theirs_change,
            identity_kind: descriptor.identity_kind,
            outcome: planned.decision.outcome.as_str().to_string(),
            reason_codes_json: serde_json::to_string(&planned.decision.reason_codes)?,
            active_draft_id,
            active_candidate_id,
            counts_json: serde_json::to_string(&planned.counts)?,
            region_count: planned.regions.len() as i64,
            dependencies_json: serde_json::to_string(&planned.bound_dependencies)?,
            group_json: serde_json::to_string(&summary)?,
        };
        self.index.upsert_mesh_group(&row)?;
        Ok(row)
    }

    /// Re-verify named refs, effective policy digest, and path locks before accepting or publishing.
    pub(crate) fn verify_mesh_operation_fresh(&self, op: &MeshOperationRow) -> Result<()> {
        if op.phase == "stale" {
            return Err(TalosError::InvalidOperation(
                "stale_candidate: mesh operation is stale; abort and restart merge".into(),
            ));
        }
        let current_head = self.read_head()?.1;
        if op.expected_target.is_some() && current_head != op.expected_target {
            self.mark_mesh_operation_stale(op)?;
            return Err(TalosError::InvalidOperation(
                "stale_candidate: target HEAD moved since mesh merge analysis".into(),
            ));
        }
        if let Some(target_ref) = &op.target_ref {
            let live_target = self.index.get_ref(target_ref)?;
            if live_target != op.expected_target {
                self.mark_mesh_operation_stale(op)?;
                return Err(TalosError::InvalidOperation(format!(
                    "stale_candidate: target ref '{target_ref}' moved since analysis"
                )));
            }
        }
        if let Some(source_ref) = &op.source_ref {
            let live_source = self.index.get_ref(source_ref)?;
            if live_source != op.expected_source {
                self.mark_mesh_operation_stale(op)?;
                return Err(TalosError::InvalidOperation(format!(
                    "stale_candidate: source ref '{source_ref}' moved since analysis"
                )));
            }
        }
        self.check_live_mesh_policy()?;
        let current_policy = self.config.merge.mesh.policy_digest()?;
        if current_policy != op.policy_digest {
            self.mark_mesh_operation_stale(op)?;
            return Err(TalosError::InvalidOperation(
                "stale_candidate: repository [merge.mesh] policy changed since analysis".into(),
            ));
        }
        Ok(())
    }

    fn mark_mesh_operation_stale(&self, op: &MeshOperationRow) -> Result<()> {
        let mut stale = op.clone();
        stale.phase = "stale".into();
        stale.updated_at = Utc::now().to_rfc3339();
        self.index.upsert_mesh_operation(&stale)
    }

    /// Prepare all outputs and deletions of a verified candidate into a `Workspace` transition.
    pub(in crate::repo) fn prepare_mesh_outputs(
        &self,
        work: &mut Workspace,
        outputs: &[CandidateOutputEntry],
        tracked_entries: &BTreeMap<String, TreeEntry>,
        captured_fingerprints: &BTreeMap<String, Option<Hash>>,
        in_place: bool,
    ) -> Result<Vec<(String, Option<TreeEntry>, bool)>> {
        let sparse = self.sparse_rules()?;
        let promises = self.promises()?;
        let mut staged_updates = Vec::with_capacity(outputs.len());

        for out in outputs {
            if let Some(lock) = self.index.get_lock(&out.path)? {
                if !self.owns_lock(&lock.owner) {
                    return Err(TalosError::PathLocked {
                        path: out.path.clone(),
                        owner: lock.owner,
                        branch: lock.branch,
                    });
                }
            }
            if in_place || captured_fingerprints.contains_key(&out.path) {
                let expected_fp = if in_place {
                    out.content_hash
                        .map(|h| file_mode::fingerprint(h, out.mode.as_deref().unwrap_or("0644")))
                } else {
                    captured_fingerprints[&out.path]
                };
                let current_fp = self
                    .capture_workspace_fingerprints(&BTreeSet::from([out.path.clone()]))?
                    .remove(&out.path)
                    .flatten();
                if current_fp != expected_fp {
                    return Err(TalosError::InvalidOperation(format!(
                        "local_edits: workspace file '{}' changed while mesh review was pending",
                        out.path
                    )));
                }
            }
            if out.deleted {
                let was_tracked = tracked_entries.contains_key(&out.path);
                if was_tracked {
                    work.prepare(&out.path, None, true, true)?;
                }
                staged_updates.push((out.path.clone(), None, false));
                continue;
            }
            let aid = out.artifact_id.ok_or_else(|| {
                TalosError::InvalidOperation(format!("missing artifact for '{}'", out.path))
            })?;
            let art = self.get_artifact(&aid)?;
            if Some(art.content_hash) != out.content_hash || Some(art.size_bytes) != out.size {
                return Err(TalosError::InvalidOperation(format!(
                    "integrity_error: candidate output '{}' disagrees with stored artifact",
                    out.path
                )));
            }
            let layout = self.load_layout(&art.content_hash)?;
            for ch in layout.referenced_chunks() {
                if !self.chunks.exists(&ch) && !promises.chunks.contains(&ch) {
                    return Err(TalosError::ChunkNotFound(ch.to_hex()));
                }
            }
            let entry = TreeEntry {
                path: out.path.clone(),
                artifact_id: aid,
                mode: out.mode.clone().unwrap_or_else(|| "0644".into()),
                hydration: out.hydration.unwrap_or(Hydration::Eager),
            };
            let deferred = entry.hydration == Hydration::Lazy
                && self
                    .index
                    .get_working_stat(&out.path)?
                    .is_some_and(|stat| !stat.hydrated);
            let materialize =
                sparse.includes(&out.path) && !deferred && !self.is_filtered(&entry, &promises)?;
            if in_place && !materialize {
                return Err(TalosError::InvalidOperation(format!(
                    "hydrate '{}' before manual adoption",
                    out.path
                )));
            }
            let tracked = tracked_entries.contains_key(&out.path);
            if materialize || tracked {
                work.prepare(
                    &out.path,
                    materialize.then_some(&entry),
                    tracked || in_place,
                    true,
                )?;
            }
            staged_updates.push((out.path.clone(), Some(entry), materialize));
        }
        Ok(staged_updates)
    }

    /// Verify no pending unapproved mesh operation exists and staged groups match approved manifests.
    pub(crate) fn verify_mesh_ready_for_commit(
        &self,
        final_entries: &BTreeMap<String, TreeEntry>,
    ) -> Result<(Option<String>, Vec<Hash>)> {
        let Some(op) = self.index.active_mesh_operation()? else {
            return Ok((None, Vec::new()));
        };
        self.verify_mesh_operation_fresh(&op)?;
        let groups = self.index.list_mesh_groups(&op.operation_id)?;
        let mut carried_derivations = Vec::new();
        for g in &groups {
            if !self.is_group_ready(&op.operation_id, g)? {
                return Err(TalosError::MergeConflict(format!(
                    "pending mesh review or unresolved decision for '{}' (outcome: {})",
                    g.group_key, g.outcome
                )));
            }
            let cid = g.active_candidate_id.ok_or_else(|| {
                TalosError::MergeConflict(format!(
                    "missing approved candidate for '{}'",
                    g.group_key
                ))
            })?;
            let desc = self.verified_mesh_candidate(&op, g, cid)?;
            self.verify_group_inventory(final_entries, &desc)?;
            self.check_mesh_inputs(&desc.bound_dependencies, final_entries)?;
            for out in &desc.outputs {
                if out.deleted {
                    if final_entries.contains_key(&out.path) {
                        return Err(TalosError::MergeConflict(format!(
                            "staged mesh diverges from approved deletion at '{}'",
                            out.path
                        )));
                    }
                } else {
                    let Some(staged) = final_entries.get(&out.path) else {
                        return Err(TalosError::MergeConflict(format!(
                            "staged mesh is missing approved member '{}'",
                            out.path
                        )));
                    };
                    if Some(staged.artifact_id) != out.artifact_id
                        || Some(staged.mode.as_str()) != out.mode.as_deref()
                        || Some(staged.hydration) != out.hydration
                    {
                        return Err(TalosError::MergeConflict(format!(
                            "staged member '{}' does not match approved candidate {}",
                            out.path, cid
                        )));
                    }
                }
            }
            if let Some(did) = desc.carry_derivation_id {
                carried_derivations.push(did);
            }
        }
        Ok((Some(op.operation_id), carried_derivations))
    }

    /// Block partial staging or file-level tampering on pending mesh paths, and invalidate on source edits.
    pub(crate) fn guard_mesh_paths_on_stage(&self, paths: &BTreeSet<String>) -> Result<()> {
        let Some(op) = self.index.active_mesh_operation()? else {
            return Ok(());
        };
        let groups = self.index.list_mesh_groups(&op.operation_id)?;
        for p in paths {
            if groups.iter().any(|g| {
                p == &g.group_key
                    || p.strip_prefix(&g.group_key)
                        .is_some_and(|s| s.starts_with('/'))
            }) {
                return Err(TalosError::MergeConflict(format!(
                    "path '{p}' belongs to a pending polyMesh merge group; use `talos resolve --region/--whole-mesh/--manual` or `talos merge --accept-auto`"
                )));
            }
        }
        Ok(())
    }

    pub(in crate::repo) fn invalidate_mesh_inputs(&self, paths: &BTreeSet<String>) -> Result<()> {
        let Some(mut op) = self.index.active_mesh_operation()? else {
            return Ok(());
        };
        let staged = self.staged_entries()?;
        let mut changed = false;
        for mut group in self.index.list_mesh_groups(&op.operation_id)? {
            let mut deps: BTreeMap<String, Option<Hash>> =
                serde_json::from_str(&group.dependencies_json)?;
            let mut stale = Vec::new();
            for (path, aid) in &mut deps {
                let actual = staged.get(path).map(|e| e.artifact_id);
                if paths.contains(path) && *aid != actual {
                    *aid = actual;
                    stale.push(path.clone());
                }
            }
            if stale.is_empty() {
                continue;
            }
            changed = true;
            let mut summary: MeshGroupSummary = serde_json::from_str(&group.group_json)?;
            group.comparison_generation += 1;
            group.active_candidate_id = None;
            group.active_draft_id = None;
            group.outcome = "regeneration_required".into();
            group.dependencies_json = serde_json::to_string(&deps)?;
            summary.comparison_generation = group.comparison_generation;
            summary.outcome.clone_from(&group.outcome);
            summary.candidate_id = None;
            summary.draft_id = None;
            summary.approved = false;
            summary.stale_inputs = stale;
            summary.reason_codes = vec!["stale_generated_mesh".into()];
            summary.next_actions = vec![
                "revalidate".into(),
                "regenerate".into(),
                "from_dir".into(),
                "abort".into(),
            ];
            summary.validation = serde_json::json!({"mandatory": "incomplete"});
            summary.region_count = 0;
            group.group_json = serde_json::to_string(&summary)?;
            group.reason_codes_json = serde_json::to_string(&summary.reason_codes)?;
            group.region_count = 0;
            self.index.upsert_mesh_group(&group)?;
        }
        if changed {
            op.operation_generation += 1;
            op.phase = self.recompute_operation_phase(&op.operation_id)?;
            self.index.upsert_mesh_operation(&op)?;
        }
        Ok(())
    }

    /// Safely abort an active mesh operation, preserving any independent live user edits.
    pub(in crate::repo) fn abort_active_mesh_operation(
        &self,
        work: &mut Workspace,
    ) -> Result<bool> {
        let Some(op) = self.index.active_mesh_operation()? else {
            return Ok(false);
        };
        let meta = self.check_mesh_abort(&op)?;
        for (path, pre_entry) in &meta.pre_entries {
            if !meta.operation_fingerprints.contains_key(path) {
                continue;
            }
            let materialize = pre_entry
                .as_ref()
                .is_some_and(|_| !meta.lazy.contains(path) && !meta.sparse.contains(path));
            work.prepare(path, pre_entry.as_ref().filter(|_| materialize), true, true)?;
        }
        work.apply()?;
        for (path, pre_entry) in &meta.pre_entries {
            self.index.delete_staging(path)?;
            self.index.delete_conflict(path)?;
            if !meta.operation_fingerprints.contains_key(path) {
                continue;
            }
            self.index.delete_working_stat(path)?;
            if let Some(entry) = pre_entry {
                let materialize = !meta.lazy.contains(path) && !meta.sparse.contains(path);
                self.refresh_stat(entry, materialize)?;
            }
        }
        self.index.delete_mesh_operation(&op.operation_id)?;
        Ok(true)
    }
}
