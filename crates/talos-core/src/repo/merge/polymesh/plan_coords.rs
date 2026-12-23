//! Coordinate-level planning and composed `polyMesh` artifact ingestion.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::cas::{Hash, Layout};
use crate::error::{Result, TalosError};
use crate::objects::{ArtifactKind, Hydration};
use crate::polymesh::changes::diff_points;
use crate::polymesh::compose::points::compose_points_dir;
use crate::polymesh::correspondence::{IdentityProofKind, SideCorrespondence};
use crate::polymesh::regions::{analyze_regions, RegionChoice};
use crate::polymesh::revision::MeshChangeKind;
use crate::polymesh::validation::{validate_mesh, CheckStatus};
use crate::polymesh::view::SemanticMeshView;
use crate::repo::merge::polymesh::candidate::CandidateOutputEntry;
use crate::repo::merge::polymesh::groups::DiscoveredMeshGroup;
use crate::repo::merge::polymesh::plan::PlannedMeshGroup;
use crate::repo::merge::polymesh::policy::decide_group;
use crate::repo::merge::polymesh::provenance::ProvenanceAssessment;
use crate::repo::TalosRepo;

impl TalosRepo {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_coordinate_group(
        &self,
        group: &DiscoveredMeshGroup,
        b_dir: &Path,
        o_dir: &Path,
        t_dir: &Path,
        vb: &SemanticMeshView,
        vo: &SemanticMeshView,
        vt: &SemanticMeshView,
        corr_o: &SideCorrespondence,
        corr_t: &SideCorrespondence,
        prov: &ProvenanceAssessment,
        region_choices: &BTreeMap<String, RegionChoice>,
        comparison_id: &Hash,
        scratch: &Path,
    ) -> Result<PlannedMeshGroup> {
        let changes = diff_points(vb, vo, vt, corr_o, corr_t).ok_or_else(|| {
            TalosError::InvalidOperation("failed to diff mapped coordinates".into())
        })?;
        let mut analysis = analyze_regions(comparison_id, vb, &changes, &[]);
        let unresolved_divergent = analysis
            .regions
            .iter()
            .any(|r| !r.divergent_points.is_empty() && !region_choices.contains_key(&r.region_id));
        let identity = if corr_o.kind == IdentityProofKind::VerifiedPermutation
            || corr_t.kind == IdentityProofKind::VerifiedPermutation
        {
            IdentityProofKind::VerifiedPermutation
        } else {
            IdentityProofKind::StableLabels
        };
        let ours_change = if corr_o.kind == IdentityProofKind::VerifiedPermutation {
            MeshChangeKind::Permutation
        } else if changes.counts.ours_changed() == 0 {
            MeshChangeKind::MetadataOnly
        } else {
            MeshChangeKind::PointMotion
        };
        let theirs_change = if corr_t.kind == IdentityProofKind::VerifiedPermutation {
            MeshChangeKind::Permutation
        } else if changes.counts.theirs_changed() == 0 {
            MeshChangeKind::MetadataOnly
        } else {
            MeshChangeKind::PointMotion
        };

        if unresolved_divergent || changes.framing_conflict {
            let decision = decide_group(
                prov.origin,
                identity,
                &analysis,
                None,
                &self.config.merge.mesh,
                changes.framing_conflict,
                false,
            );
            return Ok(PlannedMeshGroup {
                group_key: group.dir_path.clone(),
                base_digest: group.base.as_ref().map(|r| r.revision_digest),
                ours_digest: group.ours.as_ref().map(|r| r.revision_digest),
                theirs_digest: group.theirs.as_ref().map(|r| r.revision_digest),
                origin: prov.origin,
                ours_change,
                theirs_change,
                identity,
                decision,
                counts: changes.counts,
                regions: analysis.regions,
                validation: None,
                outputs: Vec::new(),
                bound_dependencies: prov.bound_dependencies.clone(),
                stale_inputs: Vec::new(),
                recipe_profile: prov.recipe_profile.clone(),
                carry_derivation_id: None,
                notes: prov.evidence.notes.clone(),
                is_draft: true,
            });
        }

        let out_dir = scratch.join("composed-points");
        compose_points_dir(
            b_dir,
            o_dir,
            t_dir,
            vb,
            vo,
            vt,
            &changes,
            &analysis.regions,
            region_choices,
            None,
            &out_dir,
        )?;
        let vout = SemanticMeshView::open(&out_dir).map_err(|e| {
            TalosError::InvalidOperation(format!("composed points read error: {e}"))
        })?;
        let validation = validate_mesh(&vout, None, None);
        if !validation.intersection_pairs.is_empty() {
            let extra: Vec<(u32, u32, String)> = validation
                .intersection_pairs
                .iter()
                .map(|&(a, b)| (a, b, "intersection".to_string()))
                .collect();
            analysis = analyze_regions(comparison_id, vb, &changes, &extra);
        }
        let all_divergent_resolved = analysis
            .regions
            .iter()
            .all(|r| r.divergent_points.is_empty() || region_choices.contains_key(&r.region_id));
        if all_divergent_resolved && validation.mandatory_status == CheckStatus::Pass {
            analysis.has_conflicts = false;
        }
        let decision = decide_group(
            prov.origin,
            identity,
            &analysis,
            Some(&validation),
            &self.config.merge.mesh,
            false,
            false,
        );

        let passed = validation.mandatory_status == CheckStatus::Pass
            && matches!(
                decision.outcome,
                super::MeshOutcome::AutoMerged | super::MeshOutcome::PossibleAutoMerge
            );
        let outputs = if passed {
            let synth_pts_layout = self.plan_synthetic_points_layout(
                &group.dir_path,
                &out_dir,
                &[group.ours_entries.clone(), group.theirs_entries.clone()],
            )?;
            self.ingest_composed_group(group, &out_dir, synth_pts_layout)?
        } else {
            Vec::new()
        };

        Ok(PlannedMeshGroup {
            group_key: group.dir_path.clone(),
            base_digest: group.base.as_ref().map(|r| r.revision_digest),
            ours_digest: group.ours.as_ref().map(|r| r.revision_digest),
            theirs_digest: group.theirs.as_ref().map(|r| r.revision_digest),
            origin: prov.origin,
            ours_change,
            theirs_change,
            identity,
            decision,
            counts: changes.counts,
            regions: analysis.regions,
            validation: Some(validation),
            outputs,
            bound_dependencies: prov.bound_dependencies.clone(),
            stale_inputs: Vec::new(),
            recipe_profile: prov.recipe_profile.clone(),
            carry_derivation_id: None,
            notes: prov.evidence.notes.clone(),
            is_draft: !passed,
        })
    }

    pub(crate) fn ingest_composed_group(
        &self,
        group: &DiscoveredMeshGroup,
        composed_dir: &Path,
        prepared_points_layout: Option<Layout>,
    ) -> Result<Vec<CandidateOutputEntry>> {
        let mut outputs = Vec::new();
        let codec_cfg = self.config.mesh_codec_config();
        for rel in &group.all_paths {
            let member_rel = rel
                .strip_prefix(&format!("{}/", group.dir_path))
                .unwrap_or(rel);
            let local_file = composed_dir.join(member_rel);
            if local_file.is_file() {
                let bytes = fs::read(&local_file)?;
                let (aid, art) = if member_rel == "points" {
                    if let Some(layout) = prepared_points_layout.clone() {
                        if layout.size_bytes == bytes.len() as u64
                            && layout.content_hash == Hash::of_bytes(&bytes)
                        {
                            let (aid, art, _, _) = self.store_ingested_layout(
                                ArtifactKind::classify(rel, &bytes),
                                layout,
                                None,
                                None,
                                crate::repo::ChunkOrigin::Prepared,
                            )?;
                            (aid, art)
                        } else {
                            let (aid, art, _, _) =
                                self.ingest_bytes_with_policy(rel, &bytes, &codec_cfg, false)?;
                            (aid, art)
                        }
                    } else {
                        let (aid, art, _, _) =
                            self.ingest_bytes_with_policy(rel, &bytes, &codec_cfg, false)?;
                        (aid, art)
                    }
                } else {
                    let (aid, art, _, _) =
                        self.ingest_bytes_with_policy(rel, &bytes, &codec_cfg, false)?;
                    (aid, art)
                };
                let hydration = if art.size_bytes >= self.config.repo.lazy_threshold_bytes {
                    Hydration::Lazy
                } else {
                    group
                        .ours_entries
                        .get(rel)
                        .or_else(|| group.theirs_entries.get(rel))
                        .map_or(Hydration::Eager, |e| e.hydration)
                };
                let ours = group.ours_entries.get(rel);
                let theirs = group.theirs_entries.get(rel);
                let base = group.base_entries.get(rel);
                let selected = if ours.map(|e| &e.mode) == base.map(|e| &e.mode) {
                    theirs
                } else {
                    ours
                };
                let mode = selected.map_or_else(|| "0644".to_string(), |e| e.mode.clone());
                outputs.push(CandidateOutputEntry {
                    path: rel.clone(),
                    artifact_id: Some(aid),
                    content_hash: Some(art.content_hash),
                    size: Some(art.size_bytes),
                    mode: Some(mode),
                    hydration: Some(hydration),
                    deleted: false,
                });
            } else if let Some(existing) = group
                .ours_entries
                .get(rel)
                .or_else(|| group.theirs_entries.get(rel))
                .or_else(|| group.base_entries.get(rel))
            {
                let art = self.get_artifact(&existing.artifact_id)?;
                outputs.push(CandidateOutputEntry {
                    path: rel.clone(),
                    artifact_id: Some(existing.artifact_id),
                    content_hash: Some(art.content_hash),
                    size: Some(art.size_bytes),
                    mode: Some(existing.mode.clone()),
                    hydration: Some(existing.hydration),
                    deleted: false,
                });
            } else {
                outputs.push(CandidateOutputEntry {
                    path: rel.clone(),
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
}
