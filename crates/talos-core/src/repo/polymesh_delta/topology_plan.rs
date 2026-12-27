//! Five-stream topology anchor encoding and four-way whole-group storage plan evaluation.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use memmap2::Mmap;

use crate::cas::polymesh_delta::write_stream;
use crate::cas::{Hash, Layout, PolyMeshRole};
use crate::error::{Result, TalosError};
use crate::polymesh::profile::Timer;
use crate::polymesh::{encode_with_gpu, points, verify_topology};
use crate::repo::polymesh_delta::anchor::{stream_meta, AnchorTuple};
use crate::repo::polymesh_delta::cost::{
    evaluate_plan, select_winning_plan, EvaluatedPlan, PatchWrites, PlanChoice, PricedStream,
};
use crate::repo::polymesh_delta::selection::{
    build_delta_layout, is_benign_codec_rejection, CapturedMember, GroupPlanReport, PlanReason,
};
use crate::repo::TalosRepo;

pub(super) struct PlannedGroup {
    pub winner: EvaluatedPlan,
    pub report: GroupPlanReport,
    pub points_patch_path: Option<PathBuf>,
    pub topo_patch_path: Option<PathBuf>,
    pub priced_points_patch: Option<PricedStream>,
    pub priced_topo_patch: Option<PricedStream>,
}

fn map_file(path: &Path) -> Result<Mmap> {
    Ok(unsafe { Mmap::map(&File::open(path)?)? })
}

impl TalosRepo {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_with_topology_anchor(
        &self,
        dir: &str,
        captured: &[CapturedMember],
        anchor: &AnchorTuple,
        skipped_alternatives: usize,
        target_dir: &Path,
        scratch: &Path,
        timing: &mut Timer,
    ) -> Result<Option<PlannedGroup>> {
        let base_dir = tempfile::tempdir_in(scratch)?;
        for (idx, name) in PolyMeshRole::BASE_NAMES.iter().enumerate() {
            write_stream(
                &self.chunks,
                &anchor.streams[idx].chunks,
                anchor.streams[idx].stream.hash,
                &base_dir.path().join(name),
            )?;
        }
        timing.lap("add.base_topology");

        let points_patch = scratch.join("points.patch");
        let topo_patch = scratch.join("topology.patch");
        let pairing = scratch.join("pairing");
        let base_points = base_dir.path().join("points");

        if let Err(err) = points::encode_patch(
            &base_points,
            &target_dir.join("points"),
            &points_patch,
            Some(&pairing),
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

        if captured[0].needs_encoding {
            points::verify(&base_points, &points_patch, captured[0].target_identity())?;
            timing.lap("add.point_trial");
        }

        if let Err(err) = encode_with_gpu(
            base_dir.path(),
            target_dir,
            &pairing,
            &topo_patch,
            scratch,
            None,
            self.chunks.cuda_preference(),
        ) {
            let err: TalosError = err.into();
            if is_benign_codec_rejection(&err) {
                return Ok(None);
            }
            return Err(err);
        }
        timing.lap("add.topology_patch");
        let _ = fs::remove_file(&pairing);

        verify_topology(
            base_dir.path(),
            target_dir,
            &topo_patch,
            [1, 2, 3].map(|i| captured[i].target_identity()),
        )?;
        timing.lap("add.topology_trial");
        base_dir.close()?;

        let mut raw_priced: [Option<PricedStream>; 4] = [None, None, None, None];
        let mut raw_layouts: [Option<Layout>; 4] = [None, None, None, None];
        for i in 0..4 {
            if captured[i].needs_encoding {
                let map = map_file(&target_dir.join(PolyMeshRole::BASE_NAMES[i]))?;
                let priced = PricedStream::analyze(&self.chunks, &map)?;
                raw_layouts[i] = Some(Layout::raw_cdc(
                    captured[i].target_hash,
                    captured[i].target_size,
                    priced.refs.clone(),
                ));
                raw_priced[i] = Some(priced);
            }
        }

        let points_needs = captured[0].needs_encoding;
        let topo_indices: Vec<usize> = (1..4).filter(|&i| captured[i].needs_encoding).collect();

        let priced_pts_patch = if points_needs {
            let map = map_file(&points_patch)?;
            let priced = PricedStream::analyze(&self.chunks, &map)?;
            let meta = stream_meta(map.len() as u64, Hash::of_bytes(&map), &priced.refs)?;
            Some((priced, meta))
        } else {
            None
        };
        let priced_topo_patch = if !topo_indices.is_empty() {
            let map = map_file(&topo_patch)?;
            let priced = PricedStream::analyze(&self.chunks, &map)?;
            let meta = stream_meta(map.len() as u64, Hash::of_bytes(&map), &priced.refs)?;
            Some((priced, meta))
        } else {
            None
        };

        let all_raw_layouts: Vec<(String, Layout)> = (0..4)
            .filter_map(|i| raw_layouts[i].clone().map(|l| (captured[i].rel.clone(), l)))
            .collect();
        let all_raw_sources: Vec<&PricedStream> =
            raw_priced.iter().filter_map(|p| p.as_ref()).collect();
        let raw_count = all_raw_layouts.len();
        let all_raw = evaluate_plan(
            &self.chunks,
            PlanChoice::AllRaw,
            all_raw_layouts,
            &all_raw_sources,
            0,
            raw_count,
            PatchWrites::default(),
        )?;

        let mut alternatives = Vec::new();
        if let Some((pts_priced, pts_meta)) = &priced_pts_patch {
            let pts_delta = build_delta_layout(
                captured[0].target_hash,
                captured[0].target_size,
                PolyMeshRole::Points,
                &anchor.streams[..1],
                pts_meta,
                &pts_priced.refs,
            )?;
            let mut layouts = vec![(captured[0].rel.clone(), pts_delta)];
            let mut sources: Vec<&PricedStream> = vec![pts_priced];
            for &i in &topo_indices {
                layouts.push((captured[i].rel.clone(), raw_layouts[i].clone().unwrap()));
                sources.push(raw_priced[i].as_ref().unwrap());
            }
            alternatives.push(evaluate_plan(
                &self.chunks,
                PlanChoice::PointsDeltaRawTopology,
                layouts,
                &sources,
                0,
                topo_indices.len(),
                PatchWrites {
                    points: true,
                    topology: false,
                },
            )?);
        }

        if let Some((topo_priced, topo_meta)) = &priced_topo_patch {
            let mut topo_deltas = Vec::new();
            for &i in &topo_indices {
                let role = PolyMeshRole::OUTPUTS[i];
                let layout = build_delta_layout(
                    captured[i].target_hash,
                    captured[i].target_size,
                    role,
                    &anchor.streams,
                    topo_meta,
                    &topo_priced.refs,
                )?;
                topo_deltas.push((captured[i].rel.clone(), layout));
            }
            if points_needs {
                let mut layouts = vec![(captured[0].rel.clone(), raw_layouts[0].clone().unwrap())];
                layouts.extend(topo_deltas.clone());
                let sources = vec![raw_priced[0].as_ref().unwrap(), topo_priced];
                alternatives.push(evaluate_plan(
                    &self.chunks,
                    PlanChoice::RawPointsTopologyDelta,
                    layouts,
                    &sources,
                    0,
                    1,
                    PatchWrites {
                        points: false,
                        topology: true,
                    },
                )?);
            } else {
                alternatives.push(evaluate_plan(
                    &self.chunks,
                    PlanChoice::RawPointsTopologyDelta,
                    topo_deltas.clone(),
                    &[topo_priced],
                    0,
                    0,
                    PatchWrites {
                        points: false,
                        topology: true,
                    },
                )?);
            }
            if let Some((pts_priced, pts_meta)) = &priced_pts_patch {
                let pts_delta = build_delta_layout(
                    captured[0].target_hash,
                    captured[0].target_size,
                    PolyMeshRole::Points,
                    &anchor.streams[..1],
                    pts_meta,
                    &pts_priced.refs,
                )?;
                let mut layouts = vec![(captured[0].rel.clone(), pts_delta)];
                layouts.extend(topo_deltas);
                alternatives.push(evaluate_plan(
                    &self.chunks,
                    PlanChoice::BothDeltas,
                    layouts,
                    &[pts_priced, topo_priced],
                    0,
                    0,
                    PatchWrites {
                        points: true,
                        topology: true,
                    },
                )?);
            }
        }

        let raw_cost = all_raw.new_cost_bytes;
        let winner = select_winning_plan(all_raw, alternatives);
        let reason = match winner.choice {
            PlanChoice::AllRaw => PlanReason::RawNoGain,
            PlanChoice::PointsDeltaRawTopology => PlanReason::PointsDelta,
            PlanChoice::RawPointsTopologyDelta | PlanChoice::BothDeltas => {
                PlanReason::TopologyDelta
            }
        };
        let report = GroupPlanReport {
            dir: dir.to_string(),
            reason,
            skipped_alternatives,
            winning_cost_bytes: winner.new_cost_bytes,
            raw_cost_bytes: raw_cost,
            retained_dependency_bytes: winner.retained_dependency_bytes,
        };
        Ok(Some(PlannedGroup {
            winner,
            report,
            points_patch_path: Some(points_patch),
            topo_patch_path: Some(topo_patch),
            priced_points_patch: priced_pts_patch.map(|(p, _)| p),
            priced_topo_patch: priced_topo_patch.map(|(p, _)| p),
        }))
    }
}
