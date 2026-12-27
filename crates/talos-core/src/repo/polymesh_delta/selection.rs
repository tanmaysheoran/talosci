//! Grouped polyMesh delta planning, points-only selection, and safe CAS persistence.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;

use memmap2::Mmap;
use serde::{Deserialize, Serialize};

use crate::cas::polymesh_delta::write_stream;
use crate::cas::{ChunkRef, Hash, Layout, LayoutBody, PolyMeshRole, PolyMeshStream};
use crate::error::{Result, TalosError};
use crate::polymesh::points;
use crate::polymesh::profile::Timer;
use crate::repo::polymesh_delta::anchor::{
    resolve_points_anchor, resolve_topology_anchors, stream_meta, PointsAnchorOutcome,
    RawStreamRef, MAX_TOPOLOGY_ENCODES,
};
use crate::repo::polymesh_delta::cost::{
    evaluate_plan, persist_priced_stream, select_winning_plan, PatchWrites, PlanChoice,
    PricedStream,
};
use crate::repo::polymesh_delta::topology_plan::PlannedGroup;
use crate::repo::{hash_file, matches_working_stat, Promises, TalosRepo, TreeEntry};

/// Structured reason explaining how the storage planner selected a group's layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanReason {
    Reused,
    PointsDelta,
    TopologyDelta,
    RawInitial,
    RawForced,
    RawNoGain,
    RawIneligible,
    RawNoCoherentAnchor,
    RawDeferredBase,
}

/// Telemetry and decision summary for one planned `polyMesh` directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupPlanReport {
    pub dir: String,
    pub reason: PlanReason,
    pub skipped_alternatives: usize,
    pub winning_cost_bytes: u64,
    pub raw_cost_bytes: u64,
    pub retained_dependency_bytes: u64,
}

pub(super) struct CapturedMember {
    pub rel: String,
    pub target_hash: Hash,
    pub target_size: u64,
    pub edited: bool,
    pub needs_encoding: bool,
}

impl CapturedMember {
    pub(super) fn target_identity(&self) -> (u64, blake3::Hash) {
        (self.target_size, (*self.target_hash.as_bytes()).into())
    }
}

fn map_file(path: &Path) -> Result<Mmap> {
    Ok(unsafe { Mmap::map(&File::open(path)?)? })
}

fn copy_stable_member(src: &Path, dst: &Path) -> Result<(Hash, u64)> {
    fs::copy(src, dst)?;
    let size = fs::metadata(dst)?.len();
    let hash = hash_file(dst)?;
    Ok((hash, size))
}

pub(super) fn build_delta_layout(
    target_hash: Hash,
    target_size: u64,
    role: PolyMeshRole,
    base_streams: &[RawStreamRef],
    patch_meta: &PolyMeshStream,
    patch_refs: &[ChunkRef],
) -> Result<Layout> {
    let mut base = Vec::with_capacity(base_streams.len());
    let mut chunks = Vec::new();
    for b in base_streams {
        base.push(b.stream.clone());
        chunks.extend_from_slice(&b.chunks);
    }
    chunks.extend_from_slice(patch_refs);
    let layout = Layout::polymesh_delta_v1(
        target_hash,
        target_size,
        role,
        base,
        patch_meta.clone(),
        chunks,
    );
    layout.validate_polymesh_delta()?;
    Ok(layout)
}

pub(super) fn is_benign_codec_rejection(err: &TalosError) -> bool {
    match err {
        TalosError::Io(io) => {
            err.storage_failure().is_none() && io.kind() == std::io::ErrorKind::InvalidData
        }
        TalosError::MeshCodec(_) => true,
        _ => false,
    }
}

impl TalosRepo {
    pub(super) fn plan_polymesh_dir(
        &self,
        dir: &str,
        members: [String; 5],
        head: &BTreeMap<String, TreeEntry>,
        branch: &str,
        promises: &Promises,
    ) -> Result<(Vec<(String, Layout)>, GroupPlanReport)> {
        let mut timing = Timer::start();
        let make_report = |reason: PlanReason| GroupPlanReport {
            dir: dir.to_string(),
            reason,
            skipped_alternatives: 0,
            winning_cost_bytes: 0,
            raw_cost_bytes: 0,
            retained_dependency_bytes: 0,
        };

        let mut head_entries = Vec::with_capacity(5);
        let mut all_stat_unchanged = true;
        for rel in &members {
            let Some(entry) = head.get(rel) else {
                return Ok((Vec::new(), make_report(PlanReason::RawInitial)));
            };
            if let Some(lock) = self.index.get_lock(rel)? {
                if lock.branch != branch || !self.owns_lock(&lock.owner) {
                    return Ok((Vec::new(), make_report(PlanReason::RawIneligible)));
                }
            }
            let path = self.checked_file(rel)?;
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => return Ok((Vec::new(), make_report(PlanReason::RawIneligible))),
            };
            if !meta.is_file() || meta.len() == 0 {
                return Ok((Vec::new(), make_report(PlanReason::RawIneligible)));
            }
            if all_stat_unchanged {
                all_stat_unchanged = match self.index.get_working_stat(rel)? {
                    Some(stat) => matches_working_stat(&stat, entry.artifact_id, &path, &meta)?,
                    None => false,
                };
            }
            head_entries.push(entry);
        }
        if all_stat_unchanged {
            return Ok((Vec::new(), make_report(PlanReason::Reused)));
        }

        let scratch = tempfile::tempdir_in(&self.talos_dir)?;
        let target_copy = scratch.path().join("target");
        fs::create_dir(&target_copy)?;
        let mut captured = Vec::with_capacity(5);
        for (i, rel) in members.iter().enumerate() {
            let art = self.get_artifact(&head_entries[i].artifact_id)?;
            let src = self.checked_file(rel)?;
            let dst = target_copy.join(PolyMeshRole::BASE_NAMES[i]);
            let (target_hash, target_size) = copy_stable_member(&src, &dst)?;
            let edited = target_hash != art.content_hash;
            let needs_encoding =
                edited && self.reusable_layout(&target_hash, target_size)?.is_none();
            captured.push(CapturedMember {
                rel: rel.clone(),
                target_hash,
                target_size,
                edited,
                needs_encoding,
            });
        }
        timing.lap("add.inspect_and_hash");

        let points_needs = captured[0].needs_encoding;
        let topology_edited = captured[1].edited || captured[2].edited || captured[3].edited;
        let topology_needs =
            captured[1].needs_encoding || captured[2].needs_encoding || captured[3].needs_encoding;
        if !points_needs && !topology_needs {
            return Ok((Vec::new(), make_report(PlanReason::Reused)));
        }

        let planned = if !topology_edited {
            match self.plan_points_only(
                dir,
                &captured,
                head_entries[0],
                &target_copy,
                scratch.path(),
                promises,
                &mut timing,
            )? {
                Some(res) => res,
                None => return Ok((Vec::new(), make_report(PlanReason::RawIneligible))),
            }
        } else {
            let topo_outcome =
                resolve_topology_anchors(self, &members, head, promises, MAX_TOPOLOGY_ENCODES)?;
            let Some(anchor) = topo_outcome.candidates.into_iter().next() else {
                let reason = if topo_outcome.deferred_seen {
                    PlanReason::RawDeferredBase
                } else {
                    PlanReason::RawNoCoherentAnchor
                };
                return Ok((Vec::new(), make_report(reason)));
            };
            match self.plan_with_topology_anchor(
                dir,
                &captured,
                &anchor,
                topo_outcome.skipped_alternatives,
                &target_copy,
                scratch.path(),
                &mut timing,
            )? {
                Some(res) => res,
                None => return Ok((Vec::new(), make_report(PlanReason::RawIneligible))),
            }
        };

        for cap in &captured {
            let live_path = self.checked_file(&cap.rel)?;
            let live_meta = fs::symlink_metadata(&live_path)?;
            if !live_meta.is_file()
                || live_meta.len() != cap.target_size
                || hash_file(&live_path)? != cap.target_hash
            {
                return Err(TalosError::InvalidOperation(format!(
                    "concurrent modification detected at '{}' during polyMesh planning",
                    cap.rel
                )));
            }
        }

        if planned.winner.choice == PlanChoice::AllRaw {
            return Ok((Vec::new(), planned.report));
        }
        if planned.winner.write_points_patch {
            if let (Some(path), Some(priced)) =
                (&planned.points_patch_path, &planned.priced_points_patch)
            {
                let map = map_file(path)?;
                persist_priced_stream(&self.chunks, &map, priced)?;
            }
        }
        if planned.winner.write_topology_patch {
            if let (Some(path), Some(priced)) =
                (&planned.topo_patch_path, &planned.priced_topo_patch)
            {
                let map = map_file(path)?;
                persist_priced_stream(&self.chunks, &map, priced)?;
            }
        }
        timing.lap("add.persist_winner");

        let delta_layouts: Vec<(String, Layout)> = planned
            .winner
            .layouts
            .into_iter()
            .filter(|(_, layout)| matches!(layout.body, LayoutBody::PolyMeshDeltaV1 { .. }))
            .collect();
        Ok((delta_layouts, planned.report))
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_points_only(
        &self,
        dir: &str,
        captured: &[CapturedMember],
        head_points: &TreeEntry,
        target_dir: &Path,
        scratch: &Path,
        promises: &Promises,
        timing: &mut Timer,
    ) -> Result<Option<PlannedGroup>> {
        let base_stream = match resolve_points_anchor(self, head_points, promises)? {
            PointsAnchorOutcome::Found { stream, .. } => stream,
            PointsAnchorOutcome::Deferred | PointsAnchorOutcome::Unavailable => return Ok(None),
        };
        if let Err(err) = crate::polymesh::foam::Mesh::open_for_decode(target_dir) {
            if is_benign_codec_rejection(&err.into()) {
                return Ok(None);
            }
        }
        let base_points = scratch.join("base-points");
        let points_patch = scratch.join("points.patch");
        write_stream(
            &self.chunks,
            &base_stream.chunks,
            base_stream.stream.hash,
            &base_points,
        )?;
        timing.lap("add.base_points");
        if let Err(err) = points::encode_patch(
            &base_points,
            &target_dir.join("points"),
            &points_patch,
            None,
            scratch,
            self.chunks.cuda_preference(),
        ) {
            let err: TalosError = err.into();
            if is_benign_codec_rejection(&err) {
                return Ok(None);
            }
            return Err(err);
        }
        timing.lap("add.point_patch");
        points::verify(&base_points, &points_patch, captured[0].target_identity())?;
        timing.lap("add.point_trial");

        let raw_map = map_file(&target_dir.join("points"))?;
        let priced_raw = PricedStream::analyze(&self.chunks, &raw_map)?;
        let raw_layout = Layout::raw_cdc(
            captured[0].target_hash,
            captured[0].target_size,
            priced_raw.refs.clone(),
        );
        let all_raw = evaluate_plan(
            &self.chunks,
            PlanChoice::AllRaw,
            vec![(captured[0].rel.clone(), raw_layout)],
            &[&priced_raw],
            0,
            1,
            PatchWrites::default(),
        )?;

        let patch_map = map_file(&points_patch)?;
        let priced_patch = PricedStream::analyze(&self.chunks, &patch_map)?;
        let patch_meta = stream_meta(
            patch_map.len() as u64,
            Hash::of_bytes(&patch_map),
            &priced_patch.refs,
        )?;
        let delta_layout = build_delta_layout(
            captured[0].target_hash,
            captured[0].target_size,
            PolyMeshRole::Points,
            std::slice::from_ref(&base_stream),
            &patch_meta,
            &priced_patch.refs,
        )?;
        let delta_plan = evaluate_plan(
            &self.chunks,
            PlanChoice::PointsDeltaRawTopology,
            vec![(captured[0].rel.clone(), delta_layout)],
            &[&priced_patch],
            0,
            0,
            PatchWrites {
                points: true,
                topology: false,
            },
        )?;

        let raw_cost = all_raw.new_cost_bytes;
        let winner = select_winning_plan(all_raw, vec![delta_plan]);
        let reason = if winner.choice == PlanChoice::AllRaw {
            PlanReason::RawNoGain
        } else {
            PlanReason::PointsDelta
        };
        let report = GroupPlanReport {
            dir: dir.to_string(),
            reason,
            skipped_alternatives: 0,
            winning_cost_bytes: winner.new_cost_bytes,
            raw_cost_bytes: raw_cost,
            retained_dependency_bytes: winner.retained_dependency_bytes,
        };
        Ok(Some(PlannedGroup {
            winner,
            report,
            points_patch_path: Some(points_patch),
            topo_patch_path: None,
            priced_points_patch: Some(priced_patch),
            priced_topo_patch: None,
        }))
    }
}
