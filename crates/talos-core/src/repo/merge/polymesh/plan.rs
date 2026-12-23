//! Unified three-way mesh group planner across direct edits, permutations, local remeshes, and generated recipes.

use std::collections::BTreeMap;

use crate::cas::{ChunkSource, Hash};
use crate::error::{Result, TalosError};
use crate::objects::TreeEntry;
use crate::polymesh::compose::interface::extract_local_cavity;
use crate::polymesh::compose::topology::compose_local_cavities;
use crate::polymesh::correspondence::{prove_stable_labels, IdentityProofKind};
use crate::polymesh::permutation::prove_permutation;
use crate::polymesh::regions::{MergeRegion, RegionAnalysis, RegionChoice};
use crate::polymesh::revision::{EditCounts, MeshChangeKind, MeshOrigin, MeshRevision};
use crate::polymesh::validation::{validate_mesh, CheckStatus, ValidationReport};
use crate::polymesh::view::SemanticMeshView;
use crate::repo::merge::polymesh::candidate::CandidateOutputEntry;
use crate::repo::merge::polymesh::groups::DiscoveredMeshGroup;
use crate::repo::merge::polymesh::policy::{decide_group, GroupDecision, MeshOutcome};
use crate::repo::TalosRepo;

/// Planned domain + storage result for a single discovered `polyMesh` group.
#[derive(Debug, Clone)]
pub struct PlannedMeshGroup {
    pub group_key: String,
    pub base_digest: Option<Hash>,
    pub ours_digest: Option<Hash>,
    pub theirs_digest: Option<Hash>,
    pub origin: MeshOrigin,
    pub ours_change: MeshChangeKind,
    pub theirs_change: MeshChangeKind,
    pub identity: IdentityProofKind,
    pub decision: GroupDecision,
    pub counts: EditCounts,
    pub regions: Vec<MergeRegion>,
    pub validation: Option<ValidationReport>,
    pub outputs: Vec<CandidateOutputEntry>,
    pub bound_dependencies: BTreeMap<String, Option<Hash>>,
    pub stale_inputs: Vec<String>,
    pub recipe_profile: Option<String>,
    pub carry_derivation_id: Option<Hash>,
    pub notes: Vec<String>,
    pub is_draft: bool,
}

fn entries_to_outputs(
    repo: &TalosRepo,
    all_paths: &std::collections::BTreeSet<String>,
    selected: &BTreeMap<String, TreeEntry>,
) -> Result<Vec<CandidateOutputEntry>> {
    let mut outputs = Vec::with_capacity(all_paths.len());
    for path in all_paths {
        if let Some(entry) = selected.get(path) {
            let art = repo.get_artifact(&entry.artifact_id)?;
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
    Ok(outputs)
}

fn dir_entries_equal(a: Option<&MeshRevision>, b: Option<&MeshRevision>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.revision_digest == y.revision_digest,
        _ => false,
    }
}

fn check_group_hydratable(repo: &TalosRepo, rev: Option<&MeshRevision>) -> Result<Option<String>> {
    let Some(rev) = rev else {
        return Ok(None);
    };
    let promises = repo.promises()?;
    for member in &rev.inventory {
        let layout = repo.load_layout(&member.content_hash)?;
        for chunk in layout.referenced_chunks() {
            if !repo.chunks().exists(&chunk) {
                if promises.chunks.contains(&chunk) {
                    return Ok(Some(member.relative_path.clone()));
                }
                return Err(TalosError::ChunkNotFound(chunk.to_hex()));
            }
        }
    }
    Ok(None)
}

impl TalosRepo {
    /// Plan a single discovered `polyMesh` group over pinned trees and optional region choices.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plan_mesh_group(
        &self,
        group: &DiscoveredMeshGroup,
        base_snap: Option<Hash>,
        ours_snap: Option<Hash>,
        theirs_snap: Option<Hash>,
        proposed_ordinary_tree: &BTreeMap<String, TreeEntry>,
        region_choices: &BTreeMap<String, RegionChoice>,
        comparison_id: &Hash,
    ) -> Result<PlannedMeshGroup> {
        self.check_live_mesh_policy()?;
        let prov = self.assess_group_provenance(
            group,
            base_snap,
            ours_snap,
            theirs_snap,
            proposed_ordinary_tree,
        )?;
        let base_digest = group.base.as_ref().map(|r| r.revision_digest);
        let ours_digest = group.ours.as_ref().map(|r| r.revision_digest);
        let theirs_digest = group.theirs.as_ref().map(|r| r.revision_digest);

        let make_blocked =
            |outcome: MeshOutcome,
             reasons: Vec<String>,
             notes: Vec<String>,
             next_actions: Vec<String>| PlannedMeshGroup {
                group_key: group.dir_path.clone(),
                base_digest,
                ours_digest,
                theirs_digest,
                origin: prov.origin,
                ours_change: MeshChangeKind::Unsupported,
                theirs_change: MeshChangeKind::Unsupported,
                identity: IdentityProofKind::Unsupported,
                decision: GroupDecision {
                    outcome,
                    reason_codes: reasons,
                    approval_required: false,
                    next_actions,
                },
                counts: EditCounts::default(),
                regions: Vec::new(),
                validation: None,
                outputs: Vec::new(),
                bound_dependencies: prov.bound_dependencies.clone(),
                stale_inputs: prov.stale_inputs.clone(),
                recipe_profile: prov.recipe_profile.clone(),
                carry_derivation_id: None,
                notes,
                is_draft: true,
            };

        if !group.coupled_with.is_empty() {
            return Ok(make_blocked(
                MeshOutcome::Blocked,
                vec!["coupled_mesh".into()],
                vec![format!(
                    "joint resolution required for {}",
                    group.coupled_with.join(", ")
                )],
                vec!["abort".into()],
            ));
        }

        for rev in [
            group.base.as_ref(),
            group.ours.as_ref(),
            group.theirs.as_ref(),
        ] {
            if let Some(missing_path) = check_group_hydratable(self, rev)? {
                return Ok(make_blocked(
                    MeshOutcome::Blocked,
                    vec!["hydrate_required".into()],
                    vec![format!("deferred chunk required for '{missing_path}'")],
                    vec!["hydrate".into(), "abort".into()],
                ));
            }
        }

        if group.has_symlink_or_unsupported_mode {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["unsupported_format".into()],
                vec!["symbolic link or unsupported file mode inside polyMesh group".into()],
                vec!["whole_mesh".into(), "abort".into()],
            ));
        }

        if !prov.stale_inputs.is_empty()
            || !prov.missing_recipe_inputs.is_empty()
            || (matches!(prov.origin, MeshOrigin::Generated | MeshOrigin::Hybrid)
                && prov.matching_derivation_id.is_none()
                && (group.ours.is_some() || group.theirs.is_some()))
        {
            let mut reasons = vec!["stale_generated_mesh".into()];
            if !prov.missing_recipe_inputs.is_empty() {
                reasons.push("missing_recipe".into());
            }
            return Ok(make_blocked(
                MeshOutcome::RegenerationRequired,
                reasons,
                prov.evidence.notes.clone(),
                vec![
                    "export_inputs".into(),
                    "regenerate".into(),
                    "from_dir".into(),
                    "abort".into(),
                ],
            ));
        }

        let o_eq_t = dir_entries_equal(group.ours.as_ref(), group.theirs.as_ref());
        let o_eq_b = dir_entries_equal(group.ours.as_ref(), group.base.as_ref());
        let t_eq_b = dir_entries_equal(group.theirs.as_ref(), group.base.as_ref());

        if o_eq_t || t_eq_b || o_eq_b {
            let selected = if o_eq_t || t_eq_b {
                &group.ours_entries
            } else {
                &group.theirs_entries
            };
            let outputs = entries_to_outputs(self, &group.all_paths, selected)?;
            return Ok(PlannedMeshGroup {
                group_key: group.dir_path.clone(),
                base_digest,
                ours_digest,
                theirs_digest,
                origin: prov.origin,
                ours_change: if o_eq_b {
                    MeshChangeKind::Identical
                } else {
                    MeshChangeKind::PointMotion
                },
                theirs_change: if t_eq_b {
                    MeshChangeKind::Identical
                } else {
                    MeshChangeKind::PointMotion
                },
                identity: IdentityProofKind::StableLabels,
                decision: GroupDecision {
                    outcome: MeshOutcome::AutoMerged,
                    reason_codes: Vec::new(),
                    approval_required: false,
                    next_actions: Vec::new(),
                },
                counts: EditCounts::default(),
                regions: Vec::new(),
                validation: None,
                outputs,
                bound_dependencies: prov.bound_dependencies,
                stale_inputs: Vec::new(),
                recipe_profile: prov.recipe_profile,
                carry_derivation_id: prov.matching_derivation_id,
                notes: vec!["exact whole-group selection".into()],
                is_draft: false,
            });
        }

        if group.base.is_none() || group.ours.is_none() || group.theirs.is_none() {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["topology_changed".into()],
                vec![
                    "group added differently or deleted on one side while modified on the other"
                        .into(),
                ],
                vec!["whole_mesh".into(), "manual".into(), "abort".into()],
            ));
        }

        if matches!(prov.origin, MeshOrigin::Generated | MeshOrigin::Hybrid) {
            return Ok(make_blocked(
                MeshOutcome::RegenerationRequired,
                vec!["generation_reconciliation_required".into()],
                vec![
                    "Divergent generated outputs require verified regeneration or replacement."
                        .into(),
                ],
                vec![
                    "export_inputs".into(),
                    "regenerate".into(),
                    "from_dir".into(),
                    "abort".into(),
                ],
            ));
        }
        if self.config.merge.mesh.require_check_mesh {
            return Ok(make_blocked(
                MeshOutcome::Blocked,
                vec!["check_mesh_required".into()],
                vec!["No trusted checkMesh report is bound to this result.".into()],
                vec!["whole_mesh".into(), "abort".into()],
            ));
        }
        if self.config.merge.mesh.auto_merge == "off" {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["policy_auto_merge_off".into()],
                vec!["mesh auto_merge is off; select --whole-mesh or --manual".into()],
                vec!["whole_mesh".into(), "manual".into(), "abort".into()],
            ));
        }

        let rev_b = group.base.as_ref().unwrap();
        let rev_o = group.ours.as_ref().unwrap();
        let rev_t = group.theirs.as_ref().unwrap();
        if !rev_b.has_core_members() || !rev_o.has_core_members() || !rev_t.has_core_members() {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["unsupported_format".into()],
                vec!["incomplete OpenFOAM polyMesh core files".into()],
                vec!["whole_mesh".into(), "abort".into()],
            ));
        }

        let ancillary_changed = |rev: &MeshRevision| -> bool {
            rev.inventory.iter().any(|m| {
                !m.role.is_core()
                    && rev_b
                        .member(&m.member_path)
                        .is_none_or(|bm| bm.content_hash != m.content_hash)
            }) || rev_b
                .inventory
                .iter()
                .any(|bm| !bm.role.is_core() && rev.member(&bm.member_path).is_none())
        };
        if ancillary_changed(rev_o) || ancillary_changed(rev_t) {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["unknown_addressing".into()],
                vec!["changed ancillary addressing requires explicit whole-mesh resolution".into()],
                vec!["whole_mesh".into(), "manual".into(), "abort".into()],
            ));
        }

        let scratch = tempfile::tempdir_in(&self.talos_dir)?;
        let b_dir = scratch.path().join("base");
        let o_dir = scratch.path().join("ours");
        let t_dir = scratch.path().join("theirs");
        self.materialize_mesh_revision_readonly(rev_b, &b_dir)?;
        self.materialize_mesh_revision_readonly(rev_o, &o_dir)?;
        self.materialize_mesh_revision_readonly(rev_t, &t_dir)?;

        let (Ok(vb), Ok(vo), Ok(vt)) = (
            SemanticMeshView::open(&b_dir),
            SemanticMeshView::open(&o_dir),
            SemanticMeshView::open(&t_dir),
        ) else {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["unsupported_format".into()],
                vec!["one or more mesh revisions fall outside the supported strict binary OpenFOAM subset".into()],
                vec!["whole_mesh".into(), "manual".into(), "abort".into()],
            ));
        };

        let mut corr_o = prove_stable_labels(&vb, &vo);
        let mut corr_t = prove_stable_labels(&vb, &vt);

        if self.config.merge.mesh.allow_permutation {
            if corr_o.kind != IdentityProofKind::StableLabels {
                corr_o = prove_permutation(&vb, &vo, None);
            }
            if corr_t.kind != IdentityProofKind::StableLabels {
                corr_t = prove_permutation(&vb, &vt, None);
            }
        }

        let both_point_mapped = matches!(
            corr_o.kind,
            IdentityProofKind::StableLabels | IdentityProofKind::VerifiedPermutation
        ) && matches!(
            corr_t.kind,
            IdentityProofKind::StableLabels | IdentityProofKind::VerifiedPermutation
        );

        if (corr_o.kind != IdentityProofKind::StableLabels
            || corr_t.kind != IdentityProofKind::StableLabels)
            && rev_b.inventory.iter().any(|m| !m.role.is_core())
        {
            return Ok(make_blocked(
                MeshOutcome::Conflict,
                vec!["unknown_addressing".into()],
                vec!["Cannot transport ancillary addressing across numbering changes.".into()],
                vec!["whole_mesh".into(), "manual".into(), "abort".into()],
            ));
        }
        if both_point_mapped {
            if corr_o.kind == IdentityProofKind::StableLabels
                && corr_t.kind == IdentityProofKind::StableLabels
            {
                for name in ["faces", "owner", "neighbour", "boundary"] {
                    let b = rev_b.member(name).unwrap().content_hash;
                    let o = rev_o.member(name).unwrap().content_hash;
                    let t = rev_t.member(name).unwrap().content_hash;
                    if o != t && b != o && b != t {
                        return Ok(make_blocked(
                            MeshOutcome::Conflict,
                            vec!["framing_conflict".into()],
                            vec![format!("conflicting {name} framing")],
                            vec!["whole_mesh".into(), "manual".into(), "abort".into()],
                        ));
                    }
                }
            }
            return self.plan_coordinate_group(
                group,
                &b_dir,
                &o_dir,
                &t_dir,
                &vb,
                &vo,
                &vt,
                &corr_o,
                &corr_t,
                &prov,
                region_choices,
                comparison_id,
                scratch.path(),
            );
        }

        if self.config.merge.mesh.allow_local_remesh {
            if let (Ok(cav_o), Ok(cav_t)) = (
                extract_local_cavity(&vb, &vo),
                extract_local_cavity(&vb, &vt),
            ) {
                let out_dir = scratch.path().join("composed-topo");
                if compose_local_cavities(&vb, &vo, &vt, &cav_o, &cav_t, &BTreeMap::new(), &out_dir)
                    .is_ok()
                {
                    let vout = SemanticMeshView::open(&out_dir).map_err(|e| {
                        TalosError::InvalidOperation(format!("composed topology read error: {e}"))
                    })?;
                    let validation = validate_mesh(&vout, None, None);
                    let empty_regions = RegionAnalysis {
                        regions: Vec::new(),
                        interacting_cells: 0,
                        has_conflicts: false,
                        has_cross_side_interactions: false,
                    };
                    let decision = decide_group(
                        prov.origin,
                        IdentityProofKind::LocalTopology,
                        &empty_regions,
                        Some(&validation),
                        &self.config.merge.mesh,
                        false,
                        true,
                    );
                    let passed = validation.mandatory_status == CheckStatus::Pass
                        && decision.outcome == MeshOutcome::PossibleAutoMerge;
                    let outputs = if passed {
                        self.ingest_composed_group(group, &out_dir, None)?
                    } else {
                        Vec::new()
                    };
                    return Ok(PlannedMeshGroup {
                        group_key: group.dir_path.clone(),
                        base_digest,
                        ours_digest,
                        theirs_digest,
                        origin: prov.origin,
                        ours_change: MeshChangeKind::LocalTopology,
                        theirs_change: MeshChangeKind::LocalTopology,
                        identity: IdentityProofKind::LocalTopology,
                        decision,
                        counts: EditCounts::default(),
                        regions: Vec::new(),
                        validation: Some(validation),
                        outputs,
                        bound_dependencies: prov.bound_dependencies,
                        stale_inputs: Vec::new(),
                        recipe_profile: prov.recipe_profile,
                        carry_derivation_id: None,
                        notes: vec!["composed disjoint interior cavity replacements".into()],
                        is_draft: !passed,
                    });
                }
            }
        }

        let mut reasons = Vec::new();
        for r in corr_o.reason_codes.iter().chain(&corr_t.reason_codes) {
            if !reasons.contains(r) {
                reasons.push(r.clone());
            }
        }
        if reasons.is_empty() {
            reasons.push("topology_changed".into());
        }
        let mut notes = corr_o.notes;
        notes.extend(corr_t.notes);
        Ok(make_blocked(
            MeshOutcome::Conflict,
            reasons,
            notes,
            vec!["whole_mesh".into(), "manual".into(), "abort".into()],
        ))
    }
}
