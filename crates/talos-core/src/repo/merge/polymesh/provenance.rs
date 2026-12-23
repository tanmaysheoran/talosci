//! Strict provenance verification, managed-origin classification, and stale generated-input detection.

use std::collections::{BTreeMap, BTreeSet};

use crate::cas::Hash;
use crate::error::{Result, TalosError};
use crate::objects::{Derivation, Snapshot, TreeEntry};
use crate::polymesh::revision::{GenerationEvidence, MeshOrigin, MeshRevision};
use crate::repo::merge::polymesh::groups::DiscoveredMeshGroup;
use crate::repo::TalosRepo;

/// Verified generation status of a mesh group relative to proposed merged repository inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceAssessment {
    pub origin: MeshOrigin,
    pub evidence: GenerationEvidence,
    pub stale_inputs: Vec<String>,
    pub matching_derivation_id: Option<Hash>,
    pub recipe_profile: Option<String>,
    pub bound_dependencies: BTreeMap<String, Option<Hash>>,
    pub missing_recipe_inputs: Vec<String>,
}

impl TalosRepo {
    /// Strictly load every `Derivation` referenced by `snapshot_id`, failing on missing or corrupt receipts.
    pub(crate) fn snapshot_derivations_strict(
        &self,
        snapshot_id: Hash,
    ) -> Result<Vec<(Hash, Derivation)>> {
        let snap: Snapshot = self.objects.get(&snapshot_id)?;
        let mut out = Vec::with_capacity(snap.derivations.len());
        for did in snap.derivations {
            let deriv: Derivation = self.objects.get(&did).map_err(|err| {
                TalosError::InvalidOperation(format!(
                    "integrity_error: unreadable derivation receipt {did} on snapshot {snapshot_id}: {err}"
                ))
            })?;
            let expected_key = Derivation::compute_key(
                &deriv.stage,
                &deriv.inputs,
                &deriv.params,
                &deriv.solver.digest,
            );
            if expected_key != deriv.derivation_key {
                return Err(TalosError::InvalidOperation(format!(
                    "integrity_error: derivation {did} key mismatch"
                )));
            }
            out.push((did, deriv));
        }
        Ok(out)
    }

    fn verify_mesh_receipt(
        &self,
        rev: &MeshRevision,
        deriv_id: Hash,
        deriv: &Derivation,
    ) -> Result<bool> {
        let core_paths: Vec<&str> = rev
            .inventory
            .iter()
            .filter(|m| m.role.is_core())
            .map(|m| m.relative_path.as_str())
            .collect();
        if core_paths.is_empty() {
            return Ok(false);
        }
        for path in &core_paths {
            let Some(&out_aid) = deriv.outputs.get(*path) else {
                return Ok(false);
            };
            let Some(member) = rev.inventory.iter().find(|m| m.relative_path == *path) else {
                return Ok(false);
            };
            if out_aid != member.artifact_id {
                return Ok(false);
            }
            let art = self.get_artifact(&out_aid)?;
            if art.content_hash != member.content_hash || art.size_bytes != member.size {
                return Err(TalosError::InvalidOperation(format!(
                    "integrity_error: derivation {deriv_id} output artifact {out_aid} disagrees with tree member '{path}'"
                )));
            }
        }
        Ok(true)
    }

    fn find_covering_receipt(
        &self,
        snapshot_opt: Option<Hash>,
        rev_opt: Option<&MeshRevision>,
    ) -> Result<Option<(Hash, Derivation)>> {
        let (Some(snap_id), Some(rev)) = (snapshot_opt, rev_opt) else {
            return Ok(None);
        };
        for (did, deriv) in self.snapshot_derivations_strict(snap_id)? {
            if self.verify_mesh_receipt(rev, did, &deriv)? {
                return Ok(Some((did, deriv)));
            }
        }
        Ok(None)
    }

    /// Classify managed origin and verify whether proposed merged inputs make a generated mesh stale.
    pub(crate) fn assess_group_provenance(
        &self,
        group: &DiscoveredMeshGroup,
        base_snap: Option<Hash>,
        ours_snap: Option<Hash>,
        theirs_snap: Option<Hash>,
        proposed_ordinary_tree: &BTreeMap<String, TreeEntry>,
    ) -> Result<ProvenanceAssessment> {
        let mesh_cfg = &self.config.merge.mesh;
        let declared_direct = mesh_cfg.authoritative_paths.iter().any(|p| {
            let clean = p.trim_matches('/');
            clean == group.dir_path || clean == group.group_key.case_root
        });
        let declared_recipe = mesh_cfg
            .generation_recipes
            .get(&group.dir_path)
            .or_else(|| mesh_cfg.generation_recipes.get(&group.group_key.case_root));

        let base_receipt = self.find_covering_receipt(base_snap, group.base.as_ref())?;
        let ours_receipt = self.find_covering_receipt(ours_snap, group.ours.as_ref())?;
        let theirs_receipt = self.find_covering_receipt(theirs_snap, group.theirs.as_ref())?;

        let selected = if group.ours_entries == group.base_entries {
            group.theirs.as_ref()
        } else {
            group.ours.as_ref()
        };
        let receipts = [
            ours_receipt.as_ref(),
            theirs_receipt.as_ref(),
            base_receipt.as_ref(),
        ];
        let mut selected_receipt = None;
        for (did, deriv) in receipts.into_iter().flatten() {
            if let Some(rev) = selected {
                if self.verify_mesh_receipt(rev, *did, deriv)? {
                    selected_receipt = Some((*did, deriv));
                    if deriv.inputs.iter().all(|(path, id)| {
                        proposed_ordinary_tree.get(path).map(|e| e.artifact_id) == Some(*id)
                    }) {
                        break;
                    }
                }
            }
        }
        let active_receipt = selected_receipt
            .as_ref()
            .map(|(id, d)| (id, *d))
            .or_else(|| receipts.into_iter().flatten().next().map(|(id, d)| (id, d)));

        let mut bound_dependencies = BTreeMap::new();
        let mut stale_inputs = Vec::new();
        let mut missing_recipe_inputs = Vec::new();

        if let Some(recipe) = declared_recipe {
            for input_path in &recipe.inputs {
                let cur_aid = proposed_ordinary_tree
                    .get(input_path)
                    .map(|entry| entry.artifact_id);
                bound_dependencies.insert(input_path.clone(), cur_aid);
                if cur_aid.is_none() {
                    missing_recipe_inputs.push(input_path.clone());
                }
            }
        }

        if let Some((did, deriv)) = active_receipt {
            for (input_path, &recorded_aid) in &deriv.inputs {
                let proposed_aid = proposed_ordinary_tree
                    .get(input_path)
                    .map(|e| e.artifact_id);
                bound_dependencies.insert(input_path.clone(), proposed_aid);
                if proposed_aid != Some(recorded_aid) {
                    stale_inputs.push(input_path.clone());
                }
            }
            if let (Some((_, ro)), Some((_, rt))) = (&ours_receipt, &theirs_receipt) {
                let all_keys: BTreeSet<&String> =
                    ro.inputs.keys().chain(rt.inputs.keys()).collect();
                for key in all_keys {
                    let proposed_aid = proposed_ordinary_tree.get(key).map(|e| e.artifact_id);
                    bound_dependencies.insert(key.clone(), proposed_aid);
                    let matches_ours = ro.inputs.get(key).copied() == proposed_aid;
                    let matches_theirs = rt.inputs.get(key).copied() == proposed_aid;
                    if !matches_ours && !matches_theirs && !stale_inputs.contains(key) {
                        stale_inputs.push(key.clone());
                    }
                }
            }
            if let Some(recipe) = declared_recipe {
                for input in &recipe.inputs {
                    if !deriv.inputs.contains_key(input) {
                        stale_inputs.push(input.clone());
                    }
                }
                if recipe.profile != deriv.profile
                    || recipe.stage.as_ref().is_some_and(|s| s != &deriv.stage)
                    || recipe.params.iter().any(|(k, v)| {
                        deriv.params.get(k).and_then(|p| p.as_str()) != Some(v.as_str())
                    })
                {
                    stale_inputs.push("recipe".into());
                }
            }
            stale_inputs.sort();
            stale_inputs.dedup();

            let is_hybrid = (ours_receipt.is_none()
                && group.ours.is_some()
                && base_receipt.is_some())
                || (theirs_receipt.is_none() && group.theirs.is_some() && base_receipt.is_some());
            let origin = if is_hybrid {
                MeshOrigin::Hybrid
            } else {
                MeshOrigin::Generated
            };
            let tool = format!("{}@{}", deriv.solver.name, deriv.solver.version);
            return Ok(ProvenanceAssessment {
                origin,
                evidence: GenerationEvidence {
                    origin,
                    recipe_digest: Some(deriv.derivation_key),
                    derivation_id: Some(*did),
                    input_inventory: deriv.inputs.clone(),
                    tool_identity: Some(tool),
                    policy_declaration: declared_recipe.map(|r| r.profile.clone()),
                    notes: if stale_inputs.is_empty() {
                        vec!["verified generation receipt matches proposed inputs".into()]
                    } else {
                        vec![format!(
                            "generation receipt is stale relative to {} modified input(s)",
                            stale_inputs.len()
                        )]
                    },
                },
                stale_inputs,
                matching_derivation_id: selected_receipt.map(|(id, _)| id),
                recipe_profile: declared_recipe
                    .map(|r| r.profile.clone())
                    .or_else(|| Some(deriv.profile.clone())),
                bound_dependencies,
                missing_recipe_inputs,
            });
        }

        if let Some(recipe) = declared_recipe {
            stale_inputs = recipe.inputs.clone();
            return Ok(ProvenanceAssessment {
                origin: MeshOrigin::Generated,
                evidence: GenerationEvidence {
                    origin: MeshOrigin::Generated,
                    recipe_digest: None,
                    derivation_id: None,
                    input_inventory: BTreeMap::new(),
                    tool_identity: None,
                    policy_declaration: Some(recipe.profile.clone()),
                    notes: vec![
                        "case declares a generation recipe but no covering receipt exists".into(),
                    ],
                },
                stale_inputs,
                matching_derivation_id: None,
                recipe_profile: Some(recipe.profile.clone()),
                bound_dependencies,
                missing_recipe_inputs,
            });
        }

        if declared_direct {
            return Ok(ProvenanceAssessment {
                origin: MeshOrigin::Direct,
                evidence: GenerationEvidence {
                    origin: MeshOrigin::Direct,
                    policy_declaration: Some("authoritative_paths".into()),
                    notes: vec!["declared authoritative direct mesh in repository policy".into()],
                    ..Default::default()
                },
                stale_inputs: Vec::new(),
                matching_derivation_id: None,
                recipe_profile: None,
                bound_dependencies,
                missing_recipe_inputs,
            });
        }

        Ok(ProvenanceAssessment {
            origin: MeshOrigin::Unknown,
            evidence: GenerationEvidence {
                origin: MeshOrigin::Unknown,
                notes: vec![
                    "no generation receipt or authoritative direct declaration found".into(),
                ],
                ..Default::default()
            },
            stale_inputs: Vec::new(),
            matching_derivation_id: None,
            recipe_profile: None,
            bound_dependencies,
            missing_recipe_inputs,
        })
    }
}
