//! Multi-parent storage anchor planning for synthesized merged OpenFOAM `points` files.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use memmap2::Mmap;

use crate::cas::polymesh_delta::write_stream;
use crate::cas::{Hash, Layout, PolyMeshRole};
use crate::error::Result;
use crate::polymesh::points;
use crate::repo::polymesh_delta::anchor::{resolve_multi_parent_points_anchors, stream_meta};
use crate::repo::polymesh_delta::cost::{
    evaluate_plan, persist_priced_stream, EvaluatedPlan, PatchWrites, PlanChoice, PricedStream,
};
use crate::repo::polymesh_delta::selection::build_delta_layout;
use crate::repo::{hash_file, TalosRepo, TreeEntry};

fn map_file(path: &Path) -> Result<Mmap> {
    Ok(unsafe { Mmap::map(&File::open(path)?)? })
}

impl TalosRepo {
    /// Encode a synthesized `points` file against coherent raw anchors from either merge parent.
    pub(crate) fn plan_synthetic_points_layout(
        &self,
        dir_path: &str,
        staged_dir: &Path,
        parent_trees: &[BTreeMap<String, TreeEntry>],
    ) -> Result<Option<Layout>> {
        if !self.config.codec.polymesh_delta {
            return Ok(None);
        }
        let points_rel = format!("{dir_path}/points");
        let points_path = staged_dir.join("points");
        if !points_path.is_file() {
            return Ok(None);
        }
        let target_size = fs::metadata(&points_path)?.len();
        let target_hash = hash_file(&points_path)?;
        if self.reusable_layout(&target_hash, target_size)?.is_some() {
            return Ok(None);
        }
        let promises = self.promises()?;
        let anchors =
            resolve_multi_parent_points_anchors(self, &points_rel, parent_trees, &promises)?;
        if anchors.is_empty() {
            return Ok(None);
        }
        let raw_map = map_file(&points_path)?;
        let priced_raw = PricedStream::analyze(&self.chunks, &raw_map)?;
        let raw_layout = Layout::raw_cdc(target_hash, target_size, priced_raw.refs.clone());
        let all_raw = evaluate_plan(
            &self.chunks,
            PlanChoice::AllRaw,
            vec![(points_rel.clone(), raw_layout)],
            &[&priced_raw],
            0,
            1,
            PatchWrites::default(),
        )?;

        let scratch = tempfile::tempdir_in(&self.talos_dir)?;
        let mut best: Option<(EvaluatedPlan, PathBuf, PricedStream)> = None;
        for (idx, (stream_ref, _, _)) in anchors.into_iter().enumerate() {
            let base_pts = scratch.path().join(format!("base-{idx}.points"));
            let patch_path = scratch.path().join(format!("patch-{idx}"));
            write_stream(
                &self.chunks,
                &stream_ref.chunks,
                stream_ref.stream.hash,
                &base_pts,
            )?;
            if points::encode_patch(
                &base_pts,
                &points_path,
                &patch_path,
                None,
                scratch.path(),
                self.chunks.cuda_preference(),
            )
            .is_err()
            {
                continue;
            }
            let target_id = (target_size, (*target_hash.as_bytes()).into());
            if points::verify(&base_pts, &patch_path, target_id).is_err() {
                continue;
            }
            let patch_map = map_file(&patch_path)?;
            let priced_patch = PricedStream::analyze(&self.chunks, &patch_map)?;
            let patch_meta = stream_meta(
                patch_map.len() as u64,
                Hash::of_bytes(&patch_map),
                &priced_patch.refs,
            )?;
            let layout = build_delta_layout(
                target_hash,
                target_size,
                PolyMeshRole::Points,
                std::slice::from_ref(&stream_ref),
                &patch_meta,
                &priced_patch.refs,
            )?;
            let plan = evaluate_plan(
                &self.chunks,
                PlanChoice::PointsDeltaRawTopology,
                vec![(points_rel.clone(), layout)],
                &[&priced_patch],
                0,
                0,
                PatchWrites {
                    points: true,
                    topology: false,
                },
            )?;
            if plan.new_cost_bytes < all_raw.new_cost_bytes {
                let replace = match &best {
                    None => true,
                    Some((prev, _, _)) => plan.new_cost_bytes < prev.new_cost_bytes,
                };
                if replace {
                    best = Some((plan, patch_path, priced_patch));
                }
            }
        }

        if let Some((plan, patch_path, priced_patch)) = best {
            let patch_map = map_file(&patch_path)?;
            persist_priced_stream(&self.chunks, &patch_map, &priced_patch)?;
            return Ok(plan.layouts.into_iter().next().map(|(_, layout)| layout));
        }
        Ok(None)
    }
}
