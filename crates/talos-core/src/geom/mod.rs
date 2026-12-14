//! 3D geometric diff & Cell-BVH sampled symmetric Hausdorff surface deviation
//! (PLAN.md §1.5 & MESH_CODEC_PLAN.md §10.4).

use std::collections::HashMap;
use std::sync::RwLock;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cas::{CellLayoutEntry, ChunkSource, Hash, Layout, LayoutBody};
use crate::error::Result;
use crate::mesh::cell::decode_cell_geom;
use crate::mesh::diff::{diff_mesh_layouts, DiffTriangle, PresentationDelta};
use crate::mesh::meta::{compute_semantic_meta_from_stl, MeshSemanticMeta};
use crate::mesh::stl::parse_binary_stl;

/// Maximum sample points drawn per direction (added -> A, removed -> B) for fast deterministic Hausdorff.
const MAX_SAMPLES_PER_DIR: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshGeomDiff {
    pub encoding_a: String,
    pub encoding_b: String,
    pub geometry_identical: bool,
    pub presentation_delta: Option<PresentationDelta>,
    pub triangle_count_a: u64,
    pub triangle_count_b: u64,
    pub added_triangles: usize,
    pub removed_triangles: usize,
    pub cells_total_b: usize,
    pub cells_reused: usize,
    pub cells_decoded_a: usize,
    pub cells_decoded_b: usize,
    pub cell_reuse_ratio: f64,
    pub geom_bytes_reused: u64,
    pub geom_bytes_total_b: u64,
    pub bbox_delta_mm: [f64; 3],
    pub frontal_area_a_m2: f64,
    pub frontal_area_b_m2: f64,
    pub frontal_area_delta_pct: Option<f64>,
    pub volume_a_cm3: f64,
    pub volume_b_cm3: f64,
    pub volume_delta_pct: Option<f64>,
    pub watertight_a: bool,
    pub watertight_b: bool,
    pub watertight_regression: bool,
    pub max_dev_mm: f64,
    pub p95_dev_mm: f64,
    pub mean_dev_mm: f64,
    pub change_bbox_min: Option<[f32; 3]>,
    pub change_bbox_max: Option<[f32; 3]>,
    /// Optional per-sample `(point_mm, dev_mm)` exported for 3D UI heatmap overlays.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub heatmap_samples: Vec<([f32; 3], f32)>,
}

/// Compute full 3D geometric diff between two stored STL layouts.
///
/// When both layouts use `mesh-cells-v1`, uses cell-hash set diff + a lazy on-demand
/// cell-level BVH so unchanged cells are skipped completely.
pub fn diff_stl_layouts<S: ChunkSource + ?Sized>(
    layout_a: &Layout,
    layout_b: &Layout,
    meta_a: Option<&MeshSemanticMeta>,
    meta_b: Option<&MeshSemanticMeta>,
    source: &S,
    include_heatmap: bool,
) -> Result<MeshGeomDiff> {
    let owned_meta_a;
    let ma = match meta_a {
        Some(m) => m,
        None => {
            let bytes = crate::mesh::decode_layout(layout_a, source)?;
            let stl = parse_binary_stl(&bytes)?;
            owned_meta_a = compute_semantic_meta_from_stl(&stl);
            &owned_meta_a
        }
    };
    let owned_meta_b;
    let mb = match meta_b {
        Some(m) => m,
        None => {
            let bytes = crate::mesh::decode_layout(layout_b, source)?;
            let stl = parse_binary_stl(&bytes)?;
            owned_meta_b = compute_semantic_meta_from_stl(&stl);
            &owned_meta_b
        }
    };

    let bbox_size_a = [
        ma.bbox_max_mm[0] - ma.bbox_min_mm[0],
        ma.bbox_max_mm[1] - ma.bbox_min_mm[1],
        ma.bbox_max_mm[2] - ma.bbox_min_mm[2],
    ];
    let bbox_size_b = [
        mb.bbox_max_mm[0] - mb.bbox_min_mm[0],
        mb.bbox_max_mm[1] - mb.bbox_min_mm[1],
        mb.bbox_max_mm[2] - mb.bbox_min_mm[2],
    ];
    let bbox_delta_mm = [
        round6(bbox_size_b[0] - bbox_size_a[0]),
        round6(bbox_size_b[1] - bbox_size_a[1]),
        round6(bbox_size_b[2] - bbox_size_a[2]),
    ];

    let frontal_area_delta_pct = pct_delta(ma.frontal_area_m2, mb.frontal_area_m2);
    let volume_delta_pct = pct_delta(ma.volume_cm3, mb.volume_cm3);
    let watertight_regression = ma.watertight && !mb.watertight;

    if let (
        LayoutBody::MeshCellsV1 { cells: cells_a, .. },
        LayoutBody::MeshCellsV1 { cells: cells_b, .. },
    ) = (&layout_a.body, &layout_b.body)
    {
        let cell_diff = diff_mesh_layouts(layout_a, layout_b, source)?;
        if cell_diff.geometry_identical {
            return Ok(MeshGeomDiff {
                encoding_a: layout_a.encoding_name().to_string(),
                encoding_b: layout_b.encoding_name().to_string(),
                geometry_identical: true,
                presentation_delta: cell_diff.presentation_delta,
                triangle_count_a: ma.triangle_count,
                triangle_count_b: mb.triangle_count,
                added_triangles: 0,
                removed_triangles: 0,
                cells_total_b: cell_diff.cells_b,
                cells_reused: cell_diff.cells_reused,
                cells_decoded_a: 0,
                cells_decoded_b: 0,
                cell_reuse_ratio: 1.0,
                geom_bytes_reused: cell_diff.geom_bytes_reused,
                geom_bytes_total_b: cell_diff.geom_bytes_total_b,
                bbox_delta_mm,
                frontal_area_a_m2: ma.frontal_area_m2,
                frontal_area_b_m2: mb.frontal_area_m2,
                frontal_area_delta_pct,
                volume_a_cm3: ma.volume_cm3,
                volume_b_cm3: mb.volume_cm3,
                volume_delta_pct,
                watertight_a: ma.watertight,
                watertight_b: mb.watertight,
                watertight_regression,
                max_dev_mm: 0.0,
                p95_dev_mm: 0.0,
                mean_dev_mm: 0.0,
                change_bbox_min: None,
                change_bbox_max: None,
                heatmap_samples: Vec::new(),
            });
        }

        // Sample ONLY changed triangles and measure distance against the opposite mesh's lazy Cell-BVH!
        let bvh_a = LazyCellBvh::new(cells_a, source);
        let bvh_b = LazyCellBvh::new(cells_b, source);

        let samples_added = sample_diff_triangles(&cell_diff.added, MAX_SAMPLES_PER_DIR);
        let samples_removed = sample_diff_triangles(&cell_diff.removed, MAX_SAMPLES_PER_DIR);

        let dists_b_to_a: Vec<([f32; 3], f32)> = samples_added
            .par_iter()
            .filter_map(|&p| bvh_a.nearest_distance(p).map(|d| (p, d)))
            .collect();
        let dists_a_to_b: Vec<([f32; 3], f32)> = samples_removed
            .par_iter()
            .filter_map(|&p| bvh_b.nearest_distance(p).map(|d| (p, d)))
            .collect();

        let mut all_dists: Vec<f64> = Vec::with_capacity(dists_b_to_a.len() + dists_a_to_b.len());
        all_dists.extend(dists_b_to_a.iter().map(|&(_, d)| d as f64));
        all_dists.extend(dists_a_to_b.iter().map(|&(_, d)| d as f64));

        let (max_dev, p95_dev, mean_dev) = summarize_deviations(&mut all_dists);
        let heatmap_samples = if include_heatmap {
            dists_b_to_a
        } else {
            Vec::new()
        };

        return Ok(MeshGeomDiff {
            encoding_a: layout_a.encoding_name().to_string(),
            encoding_b: layout_b.encoding_name().to_string(),
            geometry_identical: false,
            presentation_delta: None,
            triangle_count_a: ma.triangle_count,
            triangle_count_b: mb.triangle_count,
            added_triangles: cell_diff.added.len(),
            removed_triangles: cell_diff.removed.len(),
            cells_total_b: cell_diff.cells_b,
            cells_reused: cell_diff.cells_reused,
            cells_decoded_a: cell_diff.cells_decoded_a,
            cells_decoded_b: cell_diff.cells_decoded_b,
            cell_reuse_ratio: round6(cell_diff.cell_reuse_ratio),
            geom_bytes_reused: cell_diff.geom_bytes_reused,
            geom_bytes_total_b: cell_diff.geom_bytes_total_b,
            bbox_delta_mm,
            frontal_area_a_m2: ma.frontal_area_m2,
            frontal_area_b_m2: mb.frontal_area_m2,
            frontal_area_delta_pct,
            volume_a_cm3: ma.volume_cm3,
            volume_b_cm3: mb.volume_cm3,
            volume_delta_pct,
            watertight_a: ma.watertight,
            watertight_b: mb.watertight,
            watertight_regression,
            max_dev_mm: round6(max_dev),
            p95_dev_mm: round6(p95_dev),
            mean_dev_mm: round6(mean_dev),
            change_bbox_min: cell_diff.change_bbox_min,
            change_bbox_max: cell_diff.change_bbox_max,
            heatmap_samples,
        });
    }

    // Fallback full-mesh path when either layout is `raw-cdc` (e.g. small < 64 KiB STLs).
    let bytes_a = crate::mesh::decode_layout(layout_a, source)?;
    let bytes_b = crate::mesh::decode_layout(layout_b, source)?;
    let stl_a = parse_binary_stl(&bytes_a)?;
    let stl_b = parse_binary_stl(&bytes_b)?;

    let tris_a = stl_to_f32_tris(&stl_a);
    let tris_b = stl_to_f32_tris(&stl_b);
    let geometry_identical = layout_a.content_hash == layout_b.content_hash;

    let (max_dev, p95_dev, mean_dev, heatmap_samples) = if geometry_identical {
        (0.0, 0.0, 0.0, Vec::new())
    } else {
        let samples_a = sample_f32_triangles(&tris_a, MAX_SAMPLES_PER_DIR);
        let samples_b = sample_f32_triangles(&tris_b, MAX_SAMPLES_PER_DIR);
        let d_b_to_a: Vec<([f32; 3], f32)> = samples_b
            .par_iter()
            .map(|&p| (p, min_dist_point_to_tris(p, &tris_a)))
            .collect();
        let d_a_to_b: Vec<([f32; 3], f32)> = samples_a
            .par_iter()
            .map(|&p| (p, min_dist_point_to_tris(p, &tris_b)))
            .collect();
        let mut all: Vec<f64> = Vec::with_capacity(d_b_to_a.len() + d_a_to_b.len());
        all.extend(d_b_to_a.iter().map(|&(_, d)| d as f64));
        all.extend(d_a_to_b.iter().map(|&(_, d)| d as f64));
        let (mx, p95, mn) = summarize_deviations(&mut all);
        (
            mx,
            p95,
            mn,
            if include_heatmap {
                d_b_to_a
            } else {
                Vec::new()
            },
        )
    };

    Ok(MeshGeomDiff {
        encoding_a: layout_a.encoding_name().to_string(),
        encoding_b: layout_b.encoding_name().to_string(),
        geometry_identical,
        presentation_delta: None,
        triangle_count_a: ma.triangle_count,
        triangle_count_b: mb.triangle_count,
        added_triangles: if geometry_identical { 0 } else { tris_b.len() },
        removed_triangles: if geometry_identical { 0 } else { tris_a.len() },
        cells_total_b: 0,
        cells_reused: 0,
        cells_decoded_a: 0,
        cells_decoded_b: 0,
        cell_reuse_ratio: if geometry_identical { 1.0 } else { 0.0 },
        geom_bytes_reused: 0,
        geom_bytes_total_b: layout_b.size_bytes,
        bbox_delta_mm,
        frontal_area_a_m2: ma.frontal_area_m2,
        frontal_area_b_m2: mb.frontal_area_m2,
        frontal_area_delta_pct,
        volume_a_cm3: ma.volume_cm3,
        volume_b_cm3: mb.volume_cm3,
        volume_delta_pct,
        watertight_a: ma.watertight,
        watertight_b: mb.watertight,
        watertight_regression,
        max_dev_mm: round6(max_dev),
        p95_dev_mm: round6(p95_dev),
        mean_dev_mm: round6(mean_dev),
        change_bbox_min: None,
        change_bbox_max: None,
        heatmap_samples,
    })
}

/// Cell-level bounding-volume hierarchy that lazily decodes GEOM chunks on demand.
struct LazyCellBvh<'a, S: ChunkSource + ?Sized> {
    cells: &'a [CellLayoutEntry],
    source: &'a S,
    decoded_cache: RwLock<HashMap<Hash, Vec<[[f32; 3]; 3]>>>,
}

impl<'a, S: ChunkSource + ?Sized> LazyCellBvh<'a, S> {
    fn new(cells: &'a [CellLayoutEntry], source: &'a S) -> Self {
        Self {
            cells,
            source,
            decoded_cache: RwLock::new(HashMap::new()),
        }
    }

    /// Nearest Euclidean distance from `p` to any triangle in this mesh, pruning cells by AABB
    /// and decoding cells only when their AABB is closer than the current best distance.
    fn nearest_distance(&self, p: [f32; 3]) -> Option<f32> {
        if self.cells.is_empty() || !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return None;
        }
        // Sort candidate cells by AABB lower-bound squared distance to `p`.
        let mut candidates: Vec<(usize, f32)> = self
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| (i, point_aabb_dist_sq(p, c.bbox_min, c.bbox_max)))
            .collect();
        candidates.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));

        let mut best_d2 = f32::INFINITY;
        for (cell_idx, box_d2) in candidates {
            if box_d2 >= best_d2 {
                // Remaining cells are strictly farther away than best_d2 — prune!
                break;
            }
            let hash = self.cells[cell_idx].geom;
            let cell_d2 = self.min_dist_sq_in_cell(p, &hash)?;
            if cell_d2 < best_d2 {
                best_d2 = cell_d2;
                if best_d2 == 0.0 {
                    break;
                }
            }
        }
        if best_d2.is_finite() {
            Some(best_d2.sqrt())
        } else {
            None
        }
    }

    fn min_dist_sq_in_cell(&self, p: [f32; 3], hash: &Hash) -> Option<f32> {
        // Fast read-lock path
        if let Some(tris) = self.decoded_cache.read().ok()?.get(hash) {
            return Some(min_dist_sq_point_to_tris(p, tris));
        }
        // Decode GEOM chunk on demand
        let blob = self.source.get(hash).ok()?;
        let dec = decode_cell_geom(&blob).ok()?;
        let mut tris = Vec::with_capacity(dec.triangles.len());
        for &[i0, i1, i2] in &dec.triangles {
            let v0 = dec.vertices[i0 as usize];
            let v1 = dec.vertices[i1 as usize];
            let v2 = dec.vertices[i2 as usize];
            let t = [
                [
                    f32::from_bits(v0[0]),
                    f32::from_bits(v0[1]),
                    f32::from_bits(v0[2]),
                ],
                [
                    f32::from_bits(v1[0]),
                    f32::from_bits(v1[1]),
                    f32::from_bits(v1[2]),
                ],
                [
                    f32::from_bits(v2[0]),
                    f32::from_bits(v2[1]),
                    f32::from_bits(v2[2]),
                ],
            ];
            tris.push(t);
        }
        let d2 = min_dist_sq_point_to_tris(p, &tris);
        if let Ok(mut w) = self.decoded_cache.write() {
            w.entry(*hash).or_insert(tris);
        }
        Some(d2)
    }
}

fn sample_diff_triangles(tris: &[DiffTriangle], max_samples: usize) -> Vec<[f32; 3]> {
    if tris.is_empty() {
        return Vec::new();
    }
    let step = (tris.len() / max_samples).max(1);
    let mut pts = Vec::with_capacity(tris.len().min(max_samples));
    for t in tris.iter().step_by(step).take(max_samples) {
        let v = t.as_f32();
        let c = [
            (v[0][0] + v[1][0] + v[2][0]) / 3.0,
            (v[0][1] + v[1][1] + v[2][1]) / 3.0,
            (v[0][2] + v[1][2] + v[2][2]) / 3.0,
        ];
        if c[0].is_finite() && c[1].is_finite() && c[2].is_finite() {
            pts.push(c);
        }
    }
    pts
}

fn sample_f32_triangles(tris: &[[[f32; 3]; 3]], max_samples: usize) -> Vec<[f32; 3]> {
    if tris.is_empty() {
        return Vec::new();
    }
    let step = (tris.len() / max_samples).max(1);
    let mut pts = Vec::with_capacity(tris.len().min(max_samples));
    for v in tris.iter().step_by(step).take(max_samples) {
        let c = [
            (v[0][0] + v[1][0] + v[2][0]) / 3.0,
            (v[0][1] + v[1][1] + v[2][1]) / 3.0,
            (v[0][2] + v[1][2] + v[2][2]) / 3.0,
        ];
        if c[0].is_finite() && c[1].is_finite() && c[2].is_finite() {
            pts.push(c);
        }
    }
    pts
}

fn stl_to_f32_tris(stl: &crate::mesh::stl::BinaryStl) -> Vec<[[f32; 3]; 3]> {
    stl.vertices
        .iter()
        .map(|v| {
            [
                [
                    f32::from_bits(v[0][0]),
                    f32::from_bits(v[0][1]),
                    f32::from_bits(v[0][2]),
                ],
                [
                    f32::from_bits(v[1][0]),
                    f32::from_bits(v[1][1]),
                    f32::from_bits(v[1][2]),
                ],
                [
                    f32::from_bits(v[2][0]),
                    f32::from_bits(v[2][1]),
                    f32::from_bits(v[2][2]),
                ],
            ]
        })
        .collect()
}

#[inline]
fn point_aabb_dist_sq(p: [f32; 3], bmin: [f32; 3], bmax: [f32; 3]) -> f32 {
    let mut d2 = 0.0f32;
    for a in 0..3 {
        if p[a] < bmin[a] {
            let d = bmin[a] - p[a];
            d2 += d * d;
        } else if p[a] > bmax[a] {
            let d = p[a] - bmax[a];
            d2 += d * d;
        }
    }
    d2
}

fn min_dist_sq_point_to_tris(p: [f32; 3], tris: &[[[f32; 3]; 3]]) -> f32 {
    let mut best = f32::INFINITY;
    for t in tris {
        let d2 = point_triangle_dist_sq(p, t[0], t[1], t[2]);
        if d2 < best {
            best = d2;
            if best == 0.0 {
                break;
            }
        }
    }
    best
}

fn min_dist_point_to_tris(p: [f32; 3], tris: &[[[f32; 3]; 3]]) -> f32 {
    let d2 = min_dist_sq_point_to_tris(p, tris);
    if d2.is_finite() {
        d2.sqrt()
    } else {
        0.0
    }
}

/// Exact closest-point squared distance from point `p` to triangle `(a, b, c)`
/// (Ericson, Real-Time Collision Detection §5.1.5).
#[inline]
fn point_triangle_dist_sq(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return dist_sq(p, a);
    }

    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return dist_sq(p, b);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return dist_sq(p, add_scaled(a, ab, v));
    }

    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return dist_sq(p, c);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return dist_sq(p, add_scaled(a, ac, w));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return dist_sq(p, add_scaled(b, sub(c, b), w));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let closest = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    dist_sq(p, closest)
}

#[inline]
fn sub(u: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    [u[0] - v[0], u[1] - v[1], u[2] - v[2]]
}

#[inline]
fn dot(u: [f32; 3], v: [f32; 3]) -> f32 {
    u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
}

#[inline]
fn dist_sq(u: [f32; 3], v: [f32; 3]) -> f32 {
    let d = sub(u, v);
    dot(d, d)
}

#[inline]
fn add_scaled(a: [f32; 3], dir: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + dir[0] * s, a[1] + dir[1] * s, a[2] + dir[2] * s]
}

fn summarize_deviations(dists: &mut [f64]) -> (f64, f64, f64) {
    if dists.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    dists.sort_unstable_by(f64::total_cmp);
    let max_d = *dists.last().unwrap_or(&0.0);
    let p95_idx = ((dists.len() as f64) * 0.95).floor() as usize;
    let p95_d = dists[p95_idx.min(dists.len() - 1)];
    let mean_d = dists.iter().sum::<f64>() / (dists.len() as f64);
    (max_d, p95_d, mean_d)
}

fn pct_delta(a: f64, b: f64) -> Option<f64> {
    if a.abs() < 1e-12 {
        None
    } else {
        Some(round6(((b - a) / a) * 100.0))
    }
}

fn round6(v: f64) -> f64 {
    if !v.is_finite() || v == 0.0 {
        0.0
    } else {
        (v * 1_000_000.0).round() / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cas::InMemoryChunkStore;
    use crate::mesh::{encode_file, generate_parametric_wing_stl, MeshCodecConfig};
    use crate::objects::ArtifactKind;

    #[test]
    fn cell_bvh_hausdorff_detects_exact_flap_deflection_deviation() {
        let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 120, 32, true);
        let raw_b = generate_parametric_wing_stl(1200.0, 350.0, 18.0, 120, 32, true);

        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig::default();
        let oa = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
        let ob = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

        let gdiff = diff_stl_layouts(
            &oa.layout,
            &ob.layout,
            oa.semantic_meta.as_ref(),
            ob.semantic_meta.as_ref(),
            &store,
            true,
        )
        .unwrap();

        assert!(!gdiff.geometry_identical);
        assert!(gdiff.watertight_a && gdiff.watertight_b && !gdiff.watertight_regression);
        // 6 deg deflection on a ~126mm chord flap -> trailing edge moves ~13 mm
        assert!(
            gdiff.max_dev_mm > 5.0 && gdiff.max_dev_mm < 25.0,
            "unexpected flap deflection max_dev_mm={}",
            gdiff.max_dev_mm
        );
        assert!(gdiff.p95_dev_mm > 0.0 && gdiff.p95_dev_mm <= gdiff.max_dev_mm);
        assert!(!gdiff.heatmap_samples.is_empty());
    }
}
