//! Bounded triangulated 3D preview and offline source-input export for pending OpenFOAM mesh merges.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::cas::{atomic_write, serialize_canonical, Hash};
use crate::error::{Result, TalosError};
use crate::polymesh::regions::{MergeRegion, RegionChoice, RegionSeverity};
use crate::polymesh::revision::GenerationEvidence;
use crate::polymesh::view::SemanticMeshView;
use crate::repo::merge::polymesh::candidate::{
    CandidateDescriptor, ExportedMeshInputs, GroupEvidenceSideFile, MeshPreviewPayload,
};
use crate::repo::TalosRepo;

impl TalosRepo {
    /// Generate a bounded triangulated preview mesh for `base`, `ours`, `theirs`, or `result`.
    pub fn mesh_merge_preview(
        &self,
        group_key: &str,
        side: &str,
        max_triangles: usize,
    ) -> Result<MeshPreviewPayload> {
        let op = self.index.active_mesh_operation()?.ok_or_else(|| {
            TalosError::InvalidOperation("no pending mesh merge operation".into())
        })?;
        let groups = self.index.list_mesh_groups(&op.operation_id)?;
        let group = groups
            .into_iter()
            .find(|g| g.group_key == group_key)
            .ok_or_else(|| {
                TalosError::InvalidOperation(format!("unknown mesh group '{group_key}'"))
            })?;

        let cid_or_draft = group.active_candidate_id.or(group.active_draft_id);
        let regions: Vec<MergeRegion> = if let Some(cid) = cid_or_draft {
            if let Some(cand) = self.index.get_mesh_candidate(&op.operation_id, &cid)? {
                let desc: CandidateDescriptor = serde_json::from_str(&cand.descriptor_json)?;
                if let (Some(sf), Some(sd)) = (desc.evidence_side_file, desc.evidence_side_digest) {
                    self.read_evidence_side_file(&op.operation_id, &sf, sd)?
                        .regions
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let scratch = tempfile::tempdir_in(&self.talos_dir)?;
        let mat_dir = scratch.path().join("mesh");
        let entries = match side {
            "base" => self.entries(op.base_snapshot)?,
            "ours" => self.mesh_ours_entries(&op)?,
            "theirs" => self.entries(op.theirs_snapshot)?,
            "result" => {
                let cid = group.active_candidate_id.ok_or_else(|| {
                    TalosError::InvalidOperation(
                        "no complete validated candidate is available for result preview yet"
                            .into(),
                    )
                })?;
                let cand = self
                    .index
                    .get_mesh_candidate(&op.operation_id, &cid)?
                    .ok_or_else(|| TalosError::ObjectNotFound(cid.to_hex()))?;
                let desc: CandidateDescriptor = serde_json::from_str(&cand.descriptor_json)?;
                let mut map = BTreeMap::new();
                for out in desc.outputs {
                    if !out.deleted {
                        if let Some(aid) = out.artifact_id {
                            map.insert(
                                out.path.clone(),
                                crate::objects::TreeEntry {
                                    path: out.path,
                                    artifact_id: aid,
                                    mode: out.mode.unwrap_or_else(|| "0644".into()),
                                    hydration: out
                                        .hydration
                                        .unwrap_or(crate::objects::Hydration::Eager),
                                },
                            );
                        }
                    }
                }
                map
            }
            _ => {
                return Err(TalosError::InvalidOperation(
                    "preview side must be base, ours, theirs, or result".into(),
                ));
            }
        };

        let rev = self
            .read_mesh_revision(&entries, group_key, GenerationEvidence::default())?
            .ok_or_else(|| {
                TalosError::InvalidOperation(format!(
                    "mesh '{group_key}' is absent on side '{side}'"
                ))
            })?;
        self.materialize_mesh_revision_readonly(&rev, &mat_dir)?;
        let view = SemanticMeshView::open(&mat_dir)
            .map_err(|e| TalosError::InvalidOperation(format!("mesh preview unsupported: {e}")))?;

        let region_sources = regions
            .iter()
            .map(|region| match (region.resolution, region.severity) {
                (Some(RegionChoice::Ours), _) | (None, RegionSeverity::IndependentOurs) => 1,
                (Some(RegionChoice::Theirs), _) | (None, RegionSeverity::IndependentTheirs) => 2,
                (None, RegionSeverity::Conflict) => 3,
                _ => 0,
            })
            .collect();
        let mut cell_to_region: BTreeMap<u32, i32> = BTreeMap::new();
        for (r_idx, reg) in regions.iter().enumerate() {
            for &c in &reg.affected_cells {
                cell_to_region.entry(c).or_insert(r_idx as i32);
            }
        }

        let start_boundary = view.incidence.internal_faces();
        let total_faces = view.faces.face_count();
        let mut display_faces: Vec<usize> = (start_boundary..total_faces).collect();
        for f in 0..start_boundary {
            let own = view.incidence.owner(f);
            let nei = view.incidence.neighbour(f).unwrap();
            if cell_to_region.contains_key(&own) || cell_to_region.contains_key(&nei) {
                display_faces.push(f);
            }
        }

        let budget = max_triangles.max(1);
        let mut positions: Vec<f32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut face_source_ids: Vec<u32> = Vec::new();
        let mut face_region_indices: Vec<i32> = Vec::new();
        let mut point_remap: BTreeMap<u32, u32> = BTreeMap::new();
        let mut bmin = [f64::INFINITY; 3];
        let mut bmax = [f64::NEG_INFINITY; 3];
        let mut exact_tri_count = 0usize;
        let mut displayed_tri_count = 0usize;
        let mut displayed_face_count = 0usize;

        for &f in &display_faces {
            let verts = view.faces.face_vertices(f);
            let tris = verts.len().saturating_sub(2);
            exact_tri_count += tris;
            if displayed_tri_count + tris > budget {
                continue;
            }
            let own = view.incidence.owner(f);
            let reg_idx = cell_to_region
                .get(&own)
                .copied()
                .or_else(|| {
                    view.incidence
                        .neighbour(f)
                        .and_then(|n| cell_to_region.get(&n).copied())
                })
                .unwrap_or(-1);
            let mut mapped = Vec::with_capacity(verts.len());
            for v in verts {
                let idx = *point_remap.entry(v).or_insert_with(|| {
                    let pt = view.points.point(v as usize);
                    for a in 0..3 {
                        bmin[a] = bmin[a].min(pt[a]);
                        bmax[a] = bmax[a].max(pt[a]);
                    }
                    let next = (positions.len() / 3) as u32;
                    positions.push(pt[0] as f32);
                    positions.push(pt[1] as f32);
                    positions.push(pt[2] as f32);
                    next
                });
                mapped.push(idx);
            }
            for k in 1..mapped.len() - 1 {
                indices.push(mapped[0]);
                indices.push(mapped[k]);
                indices.push(mapped[k + 1]);
                face_source_ids.push(f as u32);
                face_region_indices.push(reg_idx);
                displayed_tri_count += 1;
            }
            displayed_face_count += 1;
        }
        if !bmin[0].is_finite() {
            bmin = [0.0; 3];
            bmax = [0.0; 3];
        }

        Ok(MeshPreviewPayload {
            group_key: group_key.to_string(),
            side: side.to_string(),
            candidate_id: group.active_candidate_id,
            positions,
            indices,
            face_source_ids,
            face_region_indices,
            region_sources,
            exact_face_count: display_faces.len(),
            displayed_face_count,
            exact_triangle_count: exact_tri_count,
            displayed_triangle_count: displayed_tri_count,
            truncated: displayed_tri_count < exact_tri_count,
            bounds: [bmin, bmax],
        })
    }

    /// Export merged generation inputs and a portable manifest to a fresh empty external directory.
    pub fn export_mesh_inputs(
        &self,
        group_key: &str,
        dest_dir: &Path,
    ) -> Result<ExportedMeshInputs> {
        let op = self.index.active_mesh_operation()?.ok_or_else(|| {
            TalosError::InvalidOperation("no pending mesh merge operation".into())
        })?;
        self.verify_mesh_operation_fresh(&op)?;
        let canon_repo = self.root.canonicalize()?;
        if dest_dir.exists() {
            let mut entries = fs::read_dir(dest_dir)?;
            if entries.next().transpose()?.is_some() {
                return Err(TalosError::InvalidOperation(
                    "export destination must be an empty directory".into(),
                ));
            }
            let canon_dest = dest_dir.canonicalize()?;
            if canon_dest.starts_with(&canon_repo) {
                return Err(TalosError::InvalidOperation(
                    "export destination must be outside the repository workspace".into(),
                ));
            }
        } else {
            fs::create_dir_all(dest_dir)?;
            let canon_dest = dest_dir.canonicalize()?;
            if canon_dest.starts_with(&canon_repo) {
                let _ = fs::remove_dir(dest_dir);
                return Err(TalosError::InvalidOperation(
                    "export destination must be outside the repository workspace".into(),
                ));
            }
        }

        let groups = self.index.list_mesh_groups(&op.operation_id)?;
        let group = groups
            .into_iter()
            .find(|g| g.group_key == group_key)
            .ok_or_else(|| {
                TalosError::InvalidOperation(format!("unknown mesh group '{group_key}'"))
            })?;
        let deps: BTreeMap<String, Option<Hash>> = serde_json::from_str(&group.dependencies_json)?;
        let staged = self.staged_entries()?;

        self.check_mesh_inputs(&deps, &staged)?;
        let mut exported_files = Vec::new();
        let mut input_hashes = BTreeMap::new();
        for (rel, dep_aid) in &deps {
            let aid = dep_aid
                .or_else(|| staged.get(rel).map(|e| e.artifact_id))
                .ok_or_else(|| {
                    TalosError::InvalidOperation(format!(
                        "required generation input '{rel}' is missing"
                    ))
                })?;
            let bytes = self.read_artifact_bytes(&aid)?;
            let out_path = dest_dir.join(rel);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out_path, &bytes)?;
            exported_files.push(rel.clone());
            input_hashes.insert(rel.clone(), Hash::of_bytes(&bytes));
        }

        let summary: serde_json::Value = serde_json::from_str(&group.group_json)?;
        let recipe_profile = summary["recipe_profile"].as_str().map(str::to_string);
        let manifest = serde_json::json!({
            "schema_version": 1,
            "operation_id": op.operation_id,
            "operation_generation": op.operation_generation,
            "comparison_generation": group.comparison_generation,
            "group_key": group_key,
            "recipe_profile": recipe_profile,
            "input_hashes": input_hashes,
            "expected_roles": ["points", "faces", "owner", "neighbour", "boundary"],
        });
        let (recipe_digest, manifest_bytes) = serialize_canonical(&manifest)?;
        let manifest_path = dest_dir.join("talos-mesh-export-manifest.json");
        atomic_write(&manifest_path, &manifest_bytes)?;

        Ok(ExportedMeshInputs {
            operation_id: op.operation_id,
            generation: op.operation_generation,
            group_key: group_key.to_string(),
            destination: dest_dir.display().to_string(),
            manifest_path: manifest_path.display().to_string(),
            exported_files,
            recipe_profile,
            recipe_digest,
        })
    }

    pub(crate) fn load_group_side_evidence(
        &self,
        op_id: &str,
        candidate_id: Hash,
    ) -> Result<(CandidateDescriptor, Option<GroupEvidenceSideFile>)> {
        let cand = self
            .index
            .get_mesh_candidate(op_id, &candidate_id)?
            .ok_or_else(|| TalosError::ObjectNotFound(candidate_id.to_hex()))?;
        let desc: CandidateDescriptor = serde_json::from_str(&cand.descriptor_json)?;
        let side = match (&desc.evidence_side_file, desc.evidence_side_digest) {
            (Some(name), Some(dig)) => Some(self.read_evidence_side_file(op_id, name, dig)?),
            _ => None,
        };
        Ok((desc, side))
    }
}
