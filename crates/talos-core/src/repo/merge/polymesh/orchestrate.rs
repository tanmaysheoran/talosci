//! Unified three-way delta orchestration combining ordinary files and grouped OpenFOAM `polyMesh` plans.

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;

use crate::cas::{serialize_canonical, Hash};
use crate::error::{Result, TalosError};
use crate::index::MeshOperationRow;
use crate::objects::{ConflictRecord, Hydration, TreeEntry};
use crate::repo::merge::polymesh::candidate::{
    MergeReportV2, MeshMergeReport, MeshOperationMetadata,
};
use crate::repo::merge::polymesh::policy::MeshOutcome;
use crate::repo::merge::CombineOutcome;
use crate::repo::workspace::Workspace;
use crate::repo::{Confirmation, Scope, TalosRepo};

/// Context passed by merge, replay, or stash adapters into the unified delta orchestrator.
pub(crate) struct DeltaContext<'a> {
    pub kind: &'a str,
    pub strategy: &'a str,
    pub source_rev: &'a str,
    pub target_ref: Option<String>,
    pub expected_target: Option<Hash>,
    pub source_ref: Option<String>,
    pub expected_source: Option<Hash>,
    pub base_snapshot: Option<Hash>,
    pub ours_snapshot: Option<Hash>,
    pub theirs_snapshot: Option<Hash>,
    pub base_evidence_json: String,
    pub lazy: Vec<String>,
    pub sparse: Vec<String>,
    pub squash: bool,
    pub actor: String,
    pub allow_persist_pending: bool,
}

/// Complete result of applying a three-way delta over both ordinary files and mesh groups.
pub(crate) struct DeltaApplyOutcome {
    pub merged_paths: Vec<String>,
    pub conflicts: Vec<ConflictRecord>,
    pub pending_mesh: Option<MeshMergeReport>,
    pub carried_derivations: Vec<Hash>,
}

impl TalosRepo {
    /// Apply a three-way delta with grouped `polyMesh` discovery before ordinary file shortcuts.
    pub(in crate::repo) fn apply_delta_with_mesh(
        &self,
        work: &mut Workspace,
        ctx: DeltaContext<'_>,
    ) -> Result<DeltaApplyOutcome> {
        let mut inputs = Confirmation::new(self, Scope::Local)?;
        for snapshot in [ctx.base_snapshot, ctx.theirs_snapshot]
            .into_iter()
            .flatten()
        {
            inputs.snapshot(&snapshot)?;
        }
        inputs.finish()?;
        let base = self.entries(ctx.base_snapshot)?;
        let ours = self.staged_entries()?;
        let theirs = self.entries(ctx.theirs_snapshot)?;

        let discovery = self.discover_mesh_groups(&base, &ours, &theirs)?;
        let sparse = self.sparse_rules()?;
        let promises = self.promises()?;

        let mut ordinary_changes: BTreeMap<String, (Option<TreeEntry>, bool)> = BTreeMap::new();
        let mut conflicts = Vec::new();
        let mut proposed_ordinary = ours.clone();
        for p in &discovery.consumed_paths {
            proposed_ordinary.remove(p);
        }

        for path in base
            .keys()
            .chain(theirs.keys())
            .filter(|p| !discovery.consumed_paths.contains(*p))
            .collect::<BTreeSet<_>>()
        {
            let b = base.get(path);
            let o = ours.get(path);
            let t = theirs.get(path);
            if o == t || b == t {
                continue;
            }
            let entry = if b == o {
                theirs.get(path).cloned()
            } else {
                match self.combine_entries(path, b, o, t)? {
                    CombineOutcome::Merged(entry) => Some(entry),
                    CombineOutcome::Conflict(kind, marked) => {
                        if let Some(bytes) = marked.filter(|_| sparse.includes(path)) {
                            let mode = o.map_or("0644", |e| e.mode.as_str());
                            work.prepare_mode_bytes(path, &bytes, mode, o.is_some(), false)?;
                        }
                        let conflict = ConflictRecord {
                            path: path.clone(),
                            base_artifact_id: b.map(|e| e.artifact_id),
                            ours_artifact_id: o.map(|e| e.artifact_id),
                            theirs_artifact_id: t.map(|e| e.artifact_id),
                            kind,
                        };
                        self.index.upsert_conflict(&conflict)?;
                        self.index.set_conflict_entries(path, o, t)?;
                        conflicts.push(conflict);
                        continue;
                    }
                }
            };
            match &entry {
                Some(e) => {
                    proposed_ordinary.insert(path.clone(), e.clone());
                }
                None => {
                    proposed_ordinary.remove(path);
                }
            }
            let materialize = if let Some(entry) = &entry {
                let previously_deferred = entry.hydration == Hydration::Lazy
                    && self
                        .index
                        .get_working_stat(path)?
                        .is_some_and(|stat| !stat.hydrated);
                sparse.includes(path)
                    && !previously_deferred
                    && !self.is_filtered(entry, &promises)?
            } else {
                false
            };
            if materialize || o.is_some() {
                work.prepare(
                    path,
                    entry.as_ref().filter(|_| materialize),
                    o.is_some(),
                    false,
                )?;
            }
            ordinary_changes.insert(path.clone(), (entry, materialize));
        }

        if discovery.groups.is_empty() {
            work.apply()?;
            for (path, (entry, materialize)) in &ordinary_changes {
                self.stage_entry(path, entry.as_ref())?;
                match entry {
                    Some(e) => self.refresh_stat(e, *materialize)?,
                    None => self.index.delete_working_stat(path)?,
                }
            }
            return Ok(DeltaApplyOutcome {
                merged_paths: ordinary_changes.into_keys().collect(),
                conflicts,
                pending_mesh: None,
                carried_derivations: Vec::new(),
            });
        }

        let op_seed = (
            "talos-mesh-op-v1",
            ctx.kind,
            ctx.base_snapshot,
            ctx.ours_snapshot,
            ctx.theirs_snapshot,
            Utc::now().timestamp_nanos_opt().unwrap_or(0),
        );
        let op_id = serialize_canonical(&op_seed)?.0.to_hex();
        let empty_choices = BTreeMap::new();
        let mut planned_groups = Vec::with_capacity(discovery.groups.len());
        for group in &discovery.groups {
            let comp_id = serialize_canonical(&(&op_id, &group.dir_path))?.0;
            let planned = self.plan_mesh_group(
                group,
                ctx.base_snapshot,
                ctx.ours_snapshot,
                ctx.theirs_snapshot,
                &proposed_ordinary,
                &empty_choices,
                &comp_id,
            )?;
            planned_groups.push(planned);
        }

        let all_mesh_auto = planned_groups
            .iter()
            .all(|g| g.decision.outcome == MeshOutcome::AutoMerged);
        let pre_paths: BTreeSet<String> = ordinary_changes
            .keys()
            .chain(conflicts.iter().map(|c| &c.path))
            .chain(discovery.consumed_paths.iter())
            .cloned()
            .collect();
        let pre_fingerprints = self.capture_workspace_fingerprints(&pre_paths)?;

        if all_mesh_auto && conflicts.is_empty() {
            let mut mesh_staged = Vec::new();
            let mut carried_derivations = Vec::new();
            for planned in &planned_groups {
                let updates = self.prepare_mesh_outputs(
                    work,
                    &planned.outputs,
                    &ours,
                    &pre_fingerprints,
                    false,
                )?;
                mesh_staged.extend(updates);
                if let Some(did) = planned.carry_derivation_id {
                    carried_derivations.push(did);
                }
            }
            work.apply()?;
            let mut merged_paths: Vec<String> = ordinary_changes.keys().cloned().collect();
            for (path, (entry, materialize)) in &ordinary_changes {
                self.stage_entry(path, entry.as_ref())?;
                match entry {
                    Some(e) => self.refresh_stat(e, *materialize)?,
                    None => self.index.delete_working_stat(path)?,
                }
            }
            for (path, entry, materialize) in mesh_staged {
                let changed = ours.get(&path) != entry.as_ref();
                self.stage_entry(&path, entry.as_ref())?;
                match &entry {
                    Some(e) => self.refresh_stat(e, materialize)?,
                    None => self.index.delete_working_stat(&path)?,
                }
                if changed {
                    merged_paths.push(path);
                }
            }
            merged_paths.sort();
            merged_paths.dedup();
            return Ok(DeltaApplyOutcome {
                merged_paths,
                conflicts: Vec::new(),
                pending_mesh: None,
                carried_derivations,
            });
        }

        if !ctx.allow_persist_pending {
            let names: Vec<String> = planned_groups
                .iter()
                .filter(|g| g.decision.outcome != MeshOutcome::AutoMerged)
                .map(|g| g.group_key.clone())
                .collect();
            return Err(TalosError::MergeConflict(format!(
                "mesh review or conflict required for: {}",
                names.join(", ")
            )));
        }

        work.apply()?;
        let ordinary_merged: Vec<String> = ordinary_changes.keys().cloned().collect();
        for (path, (entry, materialize)) in &ordinary_changes {
            self.stage_entry(path, entry.as_ref())?;
            match entry {
                Some(e) => self.refresh_stat(e, *materialize)?,
                None => self.index.delete_working_stat(path)?,
            }
        }

        let mut pre_entries = BTreeMap::new();
        for path in &pre_paths {
            pre_entries.insert(path.clone(), ours.get(path).cloned());
        }
        let policy_digest = self.config.merge.mesh.policy_digest()?;
        let (pre_state_digest, _) = serialize_canonical(&pre_fingerprints)?;
        let now = Utc::now().to_rfc3339();
        let meta = MeshOperationMetadata {
            squash: ctx.squash,
            strategy: ctx.strategy.to_string(),
            source_rev: ctx.source_rev.to_string(),
            lazy: ctx.lazy,
            sparse: ctx.sparse,
            pre_fingerprints,
            operation_fingerprints: work.planned_fingerprints(),
            pre_entries,
            ordinary_merged_paths: ordinary_merged.clone(),
            consumed_mesh_paths: discovery.consumed_paths.iter().cloned().collect(),
            region_choices: BTreeMap::new(),
        };
        let mut op = MeshOperationRow {
            workspace_id: self.index.workspace_id(),
            operation_id: op_id.clone(),
            active: true,
            kind: ctx.kind.to_string(),
            phase: "analyzing".into(),
            operation_generation: 1,
            actor: ctx.actor,
            target_ref: ctx.target_ref,
            expected_target: ctx.expected_target,
            source_ref: ctx.source_ref,
            expected_source: ctx.expected_source,
            base_snapshot: ctx.base_snapshot,
            ours_snapshot: ctx.ours_snapshot,
            theirs_snapshot: ctx.theirs_snapshot,
            base_evidence_json: ctx.base_evidence_json,
            pre_state_digest,
            enclosing_cursor: None,
            policy_digest,
            metadata_json: serde_json::to_string(&meta)?,
            created_at: now.clone(),
            updated_at: now,
        };
        self.index.upsert_mesh_operation(&op)?;
        for snap in [ctx.base_snapshot, ctx.ours_snapshot, ctx.theirs_snapshot]
            .into_iter()
            .flatten()
        {
            self.index
                .add_mesh_root(&op.operation_id, "snapshot", &snap)?;
        }

        for (disc, planned) in discovery.groups.iter().zip(&planned_groups) {
            self.persist_planned_group(&op, planned, 1, &empty_choices, None)?;
            if planned.decision.outcome != MeshOutcome::AutoMerged {
                for path in &disc.all_paths {
                    let b = base.get(path);
                    let o = ours.get(path);
                    let t = theirs.get(path);
                    if o != t {
                        let conflict = ConflictRecord {
                            path: path.clone(),
                            base_artifact_id: b.map(|e| e.artifact_id),
                            ours_artifact_id: o.map(|e| e.artifact_id),
                            theirs_artifact_id: t.map(|e| e.artifact_id),
                            kind: "binary:mesh.openfoam".into(),
                        };
                        self.index.upsert_conflict(&conflict)?;
                        self.index.set_conflict_entries(path, o, t)?;
                        conflicts.push(conflict);
                    }
                }
            }
        }
        op.phase = self.recompute_operation_phase(&op.operation_id)?;
        self.index.upsert_mesh_operation(&op)?;
        let report = self.build_mesh_merge_report(&op)?;

        Ok(DeltaApplyOutcome {
            merged_paths: ordinary_merged,
            conflicts,
            pending_mesh: Some(report),
            carried_derivations: Vec::new(),
        })
    }

    /// Apply every ready/approved mesh group into the workspace before finishing a paused merge or replay.
    pub(in crate::repo) fn apply_ready_mesh_operation(
        &self,
        work: &mut Workspace,
    ) -> Result<Vec<String>> {
        let Some(mut op) = self.index.active_mesh_operation()? else {
            return Ok(Vec::new());
        };
        self.verify_mesh_operation_fresh(&op)?;
        let groups = self.index.list_mesh_groups(&op.operation_id)?;
        for g in &groups {
            if !self.is_group_ready(&op.operation_id, g)? {
                return Err(TalosError::MergeConflict(format!(
                    "mesh group '{}' still requires review or resolution ({})",
                    g.group_key, g.outcome
                )));
            }
        }
        let meta: MeshOperationMetadata = serde_json::from_str(&op.metadata_json)?;
        let staged = self.staged_entries()?;
        let mut updates = Vec::new();
        for g in &groups {
            let cid = g.active_candidate_id.ok_or_else(|| {
                TalosError::MergeConflict(format!("missing candidate for '{}'", g.group_key))
            })?;
            let desc = self.verified_mesh_candidate(&op, g, cid)?;
            self.check_mesh_inputs(&desc.bound_dependencies, &staged)?;
            let group_updates = self.prepare_mesh_outputs(
                work,
                &desc.outputs,
                &staged,
                &meta.pre_fingerprints,
                desc.in_place,
            )?;
            updates.extend(group_updates);
        }
        work.apply()?;
        let mut applied_paths = Vec::new();
        for (path, entry, materialize) in updates {
            self.index.delete_conflict(&path)?;
            self.stage_entry(&path, entry.as_ref())?;
            match &entry {
                Some(e) => self.refresh_stat(e, materialize)?,
                None => self.index.delete_working_stat(&path)?,
            }
            applied_paths.push(path);
        }
        self.verify_mesh_ready_for_commit(&self.staged_entries()?)?;
        op.phase = "staged".into();
        op.updated_at = Utc::now().to_rfc3339();
        self.index.upsert_mesh_operation(&op)?;
        Ok(applied_paths)
    }

    /// Execute a strategy merge and return the versioned v2 envelope with full `mesh_merge` state.
    pub fn merge_v2(
        &self,
        rev: &str,
        author: Option<&str>,
        strategy: &str,
    ) -> Result<MergeReportV2> {
        let legacy = self.merge_strategy(rev, author, strategy)?;
        let pending_mesh = self.pending_mesh_merge()?;
        let pending = legacy.status == "conflict" || pending_mesh.is_some();
        Ok(MergeReportV2 {
            schema_version: 2,
            status: legacy.status,
            snapshot_id: legacy.snapshot_id,
            pending,
            published_snapshot: (!pending).then_some(legacy.snapshot_id).flatten(),
            merged_paths: legacy.merged_paths,
            conflicts: legacy.conflicts,
            mesh_merge: pending_mesh,
        })
    }

    /// Continue or abort a paused merge and return the versioned v2 envelope.
    pub fn finish_merge_v2(&self, abort: bool) -> Result<MergeReportV2> {
        let legacy = self.finish_merge(abort)?;
        let pending_mesh = self.pending_mesh_merge()?;
        let pending = legacy.status == "conflict" || pending_mesh.is_some();
        let published = (!abort && !pending && legacy.status != "squashed")
            .then_some(legacy.snapshot_id)
            .flatten();
        Ok(MergeReportV2 {
            schema_version: 2,
            status: legacy.status,
            snapshot_id: legacy.snapshot_id,
            pending,
            published_snapshot: published,
            merged_paths: legacy.merged_paths,
            conflicts: legacy.conflicts,
            mesh_merge: pending_mesh,
        })
    }

    /// Approve a candidate and, if no blockers remain on a merge, complete it automatically.
    pub fn accept_auto_mesh_merge(
        &self,
        candidate_hex: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<MergeReportV2> {
        let report =
            self.accept_mesh_candidate(candidate_hex, expected_generation, actor, request_id)?;
        let can_finish = report.phase == "ready"
            && matches!(report.kind.as_str(), "merge" | "squash")
            && self
                .index
                .list_conflicts()?
                .iter()
                .all(|c| c.kind == "binary:mesh.openfoam");
        if can_finish {
            let done = self.finish_merge(false)?;
            let remaining = self.pending_mesh_merge()?;
            return Ok(MergeReportV2 {
                schema_version: 2,
                status: done.status.clone(),
                snapshot_id: done.snapshot_id,
                pending: remaining.is_some(),
                published_snapshot: (done.status != "squashed")
                    .then_some(done.snapshot_id)
                    .flatten(),
                merged_paths: done.merged_paths,
                conflicts: done.conflicts,
                mesh_merge: remaining,
            });
        }
        Ok(MergeReportV2 {
            schema_version: 2,
            status: "conflict".into(),
            snapshot_id: None,
            pending: true,
            published_snapshot: None,
            merged_paths: Vec::new(),
            conflicts: self.index.list_conflicts()?,
            mesh_merge: Some(report),
        })
    }
}
