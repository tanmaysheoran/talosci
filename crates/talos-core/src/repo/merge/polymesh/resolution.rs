//! Public native inspection, per-region resolution, candidate approval, and revalidation APIs.

use chrono::Utc;

use crate::cas::{serialize_canonical, Hash};
use crate::error::{Result, TalosError};
use crate::index::MeshDecisionRow;
use crate::polymesh::regions::{MergeRegion, RegionChoice};
use crate::repo::merge::polymesh::candidate::{
    MeshMergeReport, MeshOperationMetadata, MeshRegionsPage,
};
use crate::repo::merge::polymesh::policy::MeshOutcome;
use crate::repo::TalosRepo;

pub(super) fn parse_choice(side: &str) -> Result<RegionChoice> {
    match side {
        "ours" => Ok(RegionChoice::Ours),
        "theirs" => Ok(RegionChoice::Theirs),
        "base" => Ok(RegionChoice::Base),
        _ => Err(TalosError::InvalidOperation(
            "region choice must be ours, theirs, or base".into(),
        )),
    }
}

impl TalosRepo {
    /// Return the active pending mesh merge report for this workspace, if any (read-only).
    pub fn pending_mesh_merge(&self) -> Result<Option<MeshMergeReport>> {
        let Some(op) = self.index.active_mesh_operation()? else {
            return Ok(None);
        };
        Ok(Some(self.build_mesh_merge_report(&op)?))
    }

    /// Return a paginated slice of regions for a pending mesh group (read-only).
    pub fn mesh_merge_regions(
        &self,
        group_key: &str,
        cursor: Option<usize>,
        limit: usize,
    ) -> Result<MeshRegionsPage> {
        let op = self.index.active_mesh_operation()?.ok_or_else(|| {
            TalosError::InvalidOperation("no pending mesh merge operation".into())
        })?;
        let group = self
            .index
            .list_mesh_groups(&op.operation_id)?
            .into_iter()
            .find(|g| g.group_key == group_key)
            .ok_or_else(|| {
                TalosError::InvalidOperation(format!("unknown mesh group '{group_key}'"))
            })?;
        let id = group.active_candidate_id.or(group.active_draft_id);
        let regions = if let Some(cid) = id {
            self.load_group_side_evidence(&op.operation_id, cid)?
                .1
                .map(|s| s.regions)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let total = regions.len();
        let start = cursor.unwrap_or(0).min(total);
        let end = start.saturating_add(limit.max(1)).min(total);
        let next_cursor = (end < total).then_some(end);
        Ok(MeshRegionsPage {
            operation_id: op.operation_id,
            generation: op.operation_generation,
            group_key: group_key.to_string(),
            candidate_or_draft_id: id,
            total,
            next_cursor,
            regions: regions[start..end].to_vec(),
        })
    }

    /// Look up one region by its authoritative stable region ID (read-only).
    pub fn mesh_merge_region(&self, group_key: &str, region_id: &str) -> Result<MergeRegion> {
        let page = self.mesh_merge_regions(group_key, Some(0), usize::MAX / 2)?;
        page.regions
            .into_iter()
            .find(|r| r.region_id == region_id)
            .ok_or_else(|| {
                TalosError::InvalidOperation(format!(
                    "region '{region_id}' not found in mesh group '{group_key}'"
                ))
            })
    }

    /// Resolve disputed edits inside one region, recompute and revalidate the group, and issue a new candidate/draft.
    pub fn resolve_mesh_region(
        &self,
        group_key: &str,
        region_id: &str,
        choice: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<MeshMergeReport> {
        let parsed_choice = parse_choice(choice)?;
        self.transition(|_| {
            let mut op = self.require_active_mesh_op(None)?;
            if self.check_idempotent_request(
                &op,
                request_id,
                "resolve_region",
                group_key,
                Some(region_id),
                &serde_json::json!({"choice":choice}),
            )? {
                return self.build_mesh_merge_report(&op);
            }
            Self::verify_generation(&op, expected_generation)?;
            self.verify_mesh_operation_fresh(&op)?;
            let group = self.require_mesh_group(&op.operation_id, group_key)?;
            let parent_id = group.active_candidate_id.or(group.active_draft_id);
            let exists = if let Some(cid) = parent_id {
                self.load_group_side_evidence(&op.operation_id, cid)?
                    .1
                    .is_some_and(|s| {
                        s.regions.iter().any(|r| {
                            r.region_id == region_id
                                && r.resolution_options.iter().any(|option| option == choice)
                        })
                    })
            } else {
                false
            };
            if !exists {
                return Err(TalosError::InvalidOperation(format!(
                    "stale or unknown region '{region_id}' in '{group_key}'"
                )));
            }

            let mut meta: MeshOperationMetadata = serde_json::from_str(&op.metadata_json)?;
            meta.region_choices
                .entry(group_key.to_string())
                .or_default()
                .insert(region_id.to_string(), parsed_choice);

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
            let proposed = self.staged_entries()?;
            let comp_id = serialize_canonical(&(&op.operation_id, group_key))?.0;
            let choices = meta
                .region_choices
                .get(group_key)
                .cloned()
                .unwrap_or_default();
            let mut planned = self.plan_mesh_group(
                disc_group,
                op.base_snapshot,
                op.ours_snapshot,
                op.theirs_snapshot,
                &proposed,
                &choices,
                &comp_id,
            )?;
            if !planned.is_draft
                && planned.decision.outcome == MeshOutcome::AutoMerged
                && !choices.is_empty()
            {
                planned.decision.outcome = MeshOutcome::PossibleAutoMerge;
                planned.decision.approval_required = true;
                planned.decision.next_actions =
                    vec!["preview".into(), "accept_auto".into(), "abort".into()];
            }

            let next_comp_gen = group.comparison_generation + 1;
            op.operation_generation += 1;
            op.metadata_json = serde_json::to_string(&meta)?;
            op.updated_at = Utc::now().to_rfc3339();
            let row =
                self.persist_planned_group(&op, &planned, next_comp_gen, &choices, parent_id)?;
            self.index.append_mesh_decision(&MeshDecisionRow {
                id: 0,
                workspace_id: op.workspace_id,
                operation_id: op.operation_id.clone(),
                group_key: group_key.to_string(),
                operation_generation: op.operation_generation,
                comparison_generation: next_comp_gen,
                region_id: Some(region_id.to_string()),
                action: "resolve_region".into(),
                candidate_or_draft_id: row.active_candidate_id.or(row.active_draft_id),
                request_id: request_id.map(str::to_string),
                actor: actor
                    .map(str::to_string)
                    .unwrap_or_else(|| self.effective_author()),
                payload_json: serde_json::json!({ "choice": choice }).to_string(),
                created_at: Utc::now().to_rfc3339(),
            })?;
            op.phase = self.recompute_operation_phase(&op.operation_id)?;
            self.index.upsert_mesh_operation(&op)?;
            self.build_mesh_merge_report(&op)
        })
    }

    /// Record explicit approval of an exact immutable validated candidate ID.
    pub fn accept_mesh_candidate(
        &self,
        candidate_hex: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<MeshMergeReport> {
        let cid = Hash::from_hex(candidate_hex.trim())?;
        self.transition(|_| {
            let mut op = self.require_active_mesh_op(None)?;
            self.verify_mesh_operation_fresh(&op)?;
            let cand_row = self
                .index
                .get_mesh_candidate(&op.operation_id, &cid)?
                .ok_or_else(|| {
                    TalosError::InvalidOperation(format!(
                        "stale_candidate: candidate {cid} does not belong to the active operation"
                    ))
                })?;
            if cand_row.is_draft {
                return Err(TalosError::InvalidOperation(
                    "cannot accept an incomplete draft; resolve conflicts first".into(),
                ));
            }
            if self.check_idempotent_request(
                &op,
                request_id,
                "approve_candidate",
                &cand_row.group_key,
                None,
                &serde_json::json!({"candidate_id":cid}),
            )? {
                return self.build_mesh_merge_report(&op);
            }
            Self::verify_generation(&op, expected_generation)?;
            let group = self.require_mesh_group(&op.operation_id, &cand_row.group_key)?;
            if group.active_candidate_id != Some(cid)
                || group.comparison_generation != cand_row.comparison_generation
            {
                return Err(TalosError::InvalidOperation(format!(
                    "stale_candidate: candidate {cid} has been superseded"
                )));
            }
            if group.outcome != "possible_auto_merge" {
                return Err(TalosError::MergeConflict(
                    "group is not eligible for approval".into(),
                ));
            }
            let desc = self.verified_mesh_candidate(&op, &group, cid)?;
            self.check_mesh_inputs(&desc.bound_dependencies, &self.staged_entries()?)?;
            op.operation_generation += 1;
            op.updated_at = Utc::now().to_rfc3339();
            self.index.append_mesh_decision(&MeshDecisionRow {
                id: 0,
                workspace_id: op.workspace_id,
                operation_id: op.operation_id.clone(),
                group_key: group.group_key.clone(),
                operation_generation: op.operation_generation,
                comparison_generation: group.comparison_generation,
                region_id: None,
                action: "approve_candidate".into(),
                candidate_or_draft_id: Some(cid),
                request_id: request_id.map(str::to_string),
                actor: actor
                    .map(str::to_string)
                    .unwrap_or_else(|| self.effective_author()),
                payload_json: serde_json::json!({"candidate_id":cid}).to_string(),
                created_at: Utc::now().to_rfc3339(),
            })?;
            op.phase = self.recompute_operation_phase(&op.operation_id)?;
            self.index.upsert_mesh_operation(&op)?;
            self.build_mesh_merge_report(&op)
        })
    }

    /// Revalidate an active mesh group against current policy and staged dependencies.
    pub fn revalidate_mesh_candidate(&self, group_key: &str) -> Result<MeshMergeReport> {
        self.transition(|_| {
            let mut op = self.require_active_mesh_op(None)?;
            let group = self.require_mesh_group(&op.operation_id, group_key)?;
            let meta: MeshOperationMetadata = serde_json::from_str(&op.metadata_json)?;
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
            let proposed = self.staged_entries()?;
            let comp_id = serialize_canonical(&(&op.operation_id, group_key))?.0;
            let choices = meta
                .region_choices
                .get(group_key)
                .cloned()
                .unwrap_or_default();
            let planned = self.plan_mesh_group(
                disc_group,
                op.base_snapshot,
                op.ours_snapshot,
                op.theirs_snapshot,
                &proposed,
                &choices,
                &comp_id,
            )?;
            self.verify_mesh_operation_fresh(&op)?;
            op.operation_generation += 1;
            op.updated_at = Utc::now().to_rfc3339();
            self.persist_planned_group(
                &op,
                &planned,
                group.comparison_generation + 1,
                &choices,
                group.active_draft_id,
            )?;
            op.phase = self.recompute_operation_phase(&op.operation_id)?;
            self.index.upsert_mesh_operation(&op)?;
            self.build_mesh_merge_report(&op)
        })
    }

    pub(super) fn require_active_mesh_op(
        &self,
        expected_generation: Option<i64>,
    ) -> Result<crate::index::MeshOperationRow> {
        let op = self.index.active_mesh_operation()?.ok_or_else(|| {
            TalosError::InvalidOperation("no pending mesh merge operation".into())
        })?;
        Self::verify_generation(&op, expected_generation)?;
        Ok(op)
    }

    pub(super) fn verify_generation(
        op: &crate::index::MeshOperationRow,
        expected_generation: Option<i64>,
    ) -> Result<()> {
        if let Some(exp) = expected_generation {
            if op.operation_generation != exp {
                return Err(TalosError::InvalidOperation(format!(
                    "stale_candidate: expected operation generation {exp}, active generation is {}",
                    op.operation_generation
                )));
            }
        }
        Ok(())
    }

    pub(super) fn require_mesh_group(
        &self,
        op_id: &str,
        group_key: &str,
    ) -> Result<crate::index::MeshGroupRow> {
        self.index
            .list_mesh_groups(op_id)?
            .into_iter()
            .find(|g| g.group_key == group_key)
            .ok_or_else(|| {
                TalosError::InvalidOperation(format!("unknown mesh group '{group_key}'"))
            })
    }

    pub(super) fn check_idempotent_request(
        &self,
        op: &crate::index::MeshOperationRow,
        request_id: Option<&str>,
        action: &str,
        group_key: &str,
        region_id: Option<&str>,
        payload: &serde_json::Value,
    ) -> Result<bool> {
        let Some(req) = request_id else {
            return Ok(false);
        };
        let decisions = self.index.list_mesh_decisions(&op.operation_id)?;
        if let Some(prev) = decisions
            .iter()
            .find(|d| d.request_id.as_deref() == Some(req))
        {
            if prev.action == action
                && prev.group_key == group_key
                && prev.region_id.as_deref() == region_id
                && serde_json::from_str::<serde_json::Value>(&prev.payload_json)? == *payload
            {
                return Ok(true);
            }
            return Err(TalosError::InvalidOperation(format!(
                "request_id '{req}' was already used for a different action"
            )));
        }
        Ok(false)
    }

    pub(crate) fn recompute_operation_phase(&self, op_id: &str) -> Result<String> {
        let groups = self.index.list_mesh_groups(op_id)?;
        let mut needs_resolution = false;
        let mut needs_regeneration = false;
        let mut needs_review = false;
        for g in &groups {
            if self.is_group_ready(op_id, g)? {
                continue;
            }
            match g.outcome.as_str() {
                "conflict" | "blocked" => needs_resolution = true,
                "regeneration_required" => needs_regeneration = true,
                _ => needs_review = true,
            }
        }
        Ok(if needs_resolution {
            "needs_resolution".into()
        } else if needs_regeneration {
            "needs_regeneration".into()
        } else if needs_review {
            "needs_review".into()
        } else {
            "ready".into()
        })
    }
}
