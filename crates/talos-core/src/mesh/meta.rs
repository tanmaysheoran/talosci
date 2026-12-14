//! Semantic geometry metadata computed from welded binary STL data
//! (MESH_CODEC_PLAN.md §10.3 & PLAN.md §1.3).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::cas::canon_f32;
use crate::mesh::canon::CanonicalTriangle;
use crate::mesh::key::vertex_key_from_bits;
use crate::mesh::stl::BinaryStl;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshSemanticMeta {
    pub triangle_count: u64,
    pub vertex_count: u64,
    pub watertight: bool,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub surface_area_mm2: f64,
    pub frontal_area_m2: f64,
    pub volume_cm3: f64,
    pub degenerate_triangle_count: u64,
    pub duplicate_triangle_count: u64,
    pub non_finite_vertex_count: u64,
}

#[inline]
fn canon_f64(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        0.0
    } else {
        // Round to 6 decimal places for cross-platform canonical JSON stability
        (v * 1_000_000.0).round() / 1_000_000.0
    }
}

/// Compute `MeshSemanticMeta` directly from canonically sorted triangles (zero second parse!).
pub fn compute_semantic_meta_from_canonical(sorted_tris: &[CanonicalTriangle]) -> MeshSemanticMeta {
    let mut vertex_ids: HashMap<u128, u32> = HashMap::with_capacity(sorted_tris.len());
    let mut next_vid: u32 = 0;

    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];
    let mut any_finite = [false; 3];
    let mut non_finite_vertex_count: u64 = 0;
    let mut degenerate_triangle_count: u64 = 0;
    let mut duplicate_triangle_count: u64 = 0;

    // Directed edge counts for watertightness:
    // For a closed manifold oriented mesh, every undirected edge {u, v} (u < v)
    // must appear exactly once as (u -> v) and once as (v -> u).
    let mut edge_counts: HashMap<(u32, u32), (u32, u32)> =
        HashMap::with_capacity(sorted_tris.len() * 3 / 2);

    let mut surface_area_mm2: f64 = 0.0;
    let mut signed_volume_mm3_x6: f64 = 0.0;
    let mut finite_tris_yz: Vec<[[f64; 2]; 3]> = Vec::with_capacity(sorted_tris.len());

    let mut prev_keys: Option<[u128; 3]> = None;

    for t in sorted_tris {
        if let Some(pk) = prev_keys {
            if pk == t.keys {
                duplicate_triangle_count += 1;
            }
        }
        prev_keys = Some(t.keys);

        let mut vids = [0u32; 3];
        let mut pts = [[0.0f64; 3]; 3];
        let mut tri_finite = true;

        for i in 0..3 {
            let k = t.keys[i];
            let raw = t.verts[i];
            let vid = *vertex_ids.entry(k).or_insert_with(|| {
                let id = next_vid;
                next_vid += 1;
                let mut v_finite = true;
                for axis in 0..3 {
                    let fv = f32::from_bits(raw[axis]);
                    if fv.is_finite() {
                        let dv = canon_f32(fv) as f64;
                        any_finite[axis] = true;
                        if dv < bmin[axis] {
                            bmin[axis] = dv;
                        }
                        if dv > bmax[axis] {
                            bmax[axis] = dv;
                        }
                    } else {
                        v_finite = false;
                    }
                }
                if !v_finite {
                    non_finite_vertex_count += 1;
                }
                id
            });
            vids[i] = vid;
            for axis in 0..3 {
                let fv = f32::from_bits(raw[axis]);
                if !fv.is_finite() {
                    tri_finite = false;
                }
                pts[i][axis] = fv as f64;
            }
        }

        if vids[0] == vids[1] || vids[1] == vids[2] || vids[2] == vids[0] {
            degenerate_triangle_count += 1;
            continue;
        }

        // Record oriented edges for watertightness check
        for &(a, b) in &[(vids[0], vids[1]), (vids[1], vids[2]), (vids[2], vids[0])] {
            if a < b {
                edge_counts.entry((a, b)).or_insert((0, 0)).0 += 1;
            } else {
                edge_counts.entry((b, a)).or_insert((0, 0)).1 += 1;
            }
        }

        if !tri_finite {
            continue;
        }

        let e1 = [
            pts[1][0] - pts[0][0],
            pts[1][1] - pts[0][1],
            pts[1][2] - pts[0][2],
        ];
        let e2 = [
            pts[2][0] - pts[0][0],
            pts[2][1] - pts[0][1],
            pts[2][2] - pts[0][2],
        ];
        let cx = e1[1] * e2[2] - e1[2] * e2[1];
        let cy = e1[2] * e2[0] - e1[0] * e2[2];
        let cz = e1[0] * e2[1] - e1[1] * e2[0];
        let cross_len = (cx * cx + cy * cy + cz * cz).sqrt();

        if cross_len == 0.0 || !cross_len.is_finite() {
            degenerate_triangle_count += 1;
            continue;
        }

        surface_area_mm2 += 0.5 * cross_len;

        // Signed tetrahedron volume * 6 = v0 . (v1 x v2)
        let v1xv2_x = pts[1][1] * pts[2][2] - pts[1][2] * pts[2][1];
        let v1xv2_y = pts[1][2] * pts[2][0] - pts[1][0] * pts[2][2];
        let v1xv2_z = pts[1][0] * pts[2][1] - pts[1][1] * pts[2][0];
        signed_volume_mm3_x6 += pts[0][0] * v1xv2_x + pts[0][1] * v1xv2_y + pts[0][2] * v1xv2_z;

        finite_tris_yz.push([
            [pts[0][1], pts[0][2]],
            [pts[1][1], pts[1][2]],
            [pts[2][1], pts[2][2]],
        ]);
    }

    for axis in 0..3 {
        if !any_finite[axis] {
            bmin[axis] = 0.0;
            bmax[axis] = 0.0;
        }
    }

    let watertight = !sorted_tris.is_empty()
        && degenerate_triangle_count == 0
        && non_finite_vertex_count == 0
        && !edge_counts.is_empty()
        && edge_counts.values().all(|&(fwd, rev)| fwd == 1 && rev == 1);

    let frontal_area_mm2 =
        compute_yz_projected_area_mm2(&finite_tris_yz, [bmin[1], bmin[2]], [bmax[1], bmax[2]]);
    let volume_cm3 = (signed_volume_mm3_x6.abs() / 6.0) / 1000.0;

    MeshSemanticMeta {
        triangle_count: sorted_tris.len() as u64,
        vertex_count: next_vid as u64,
        watertight,
        bbox_min_mm: [canon_f64(bmin[0]), canon_f64(bmin[1]), canon_f64(bmin[2])],
        bbox_max_mm: [canon_f64(bmax[0]), canon_f64(bmax[1]), canon_f64(bmax[2])],
        surface_area_mm2: canon_f64(surface_area_mm2),
        frontal_area_m2: canon_f64(frontal_area_mm2 / 1_000_000.0),
        volume_cm3: canon_f64(volume_cm3),
        degenerate_triangle_count,
        duplicate_triangle_count,
        non_finite_vertex_count,
    }
}

/// Compute `MeshSemanticMeta` directly from a parsed `BinaryStl` (used when falling back to `raw-cdc`).
pub fn compute_semantic_meta_from_stl(stl: &BinaryStl) -> MeshSemanticMeta {
    let mut tris: Vec<CanonicalTriangle> = stl
        .vertices
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let k0 = vertex_key_from_bits(v[0]);
            let k1 = vertex_key_from_bits(v[1]);
            let k2 = vertex_key_from_bits(v[2]);
            CanonicalTriangle {
                verts: v,
                keys: [k0, k1, k2],
                rot: 0,
                file_idx: i as u32,
            }
        })
        .collect();
    tris.sort_unstable_by(|a, b| {
        a.keys
            .cmp(&b.keys)
            .then_with(|| a.file_idx.cmp(&b.file_idx))
    });
    compute_semantic_meta_from_canonical(&tris)
}

/// Accurate 2D YZ-plane silhouette area via a 512x512 bitset rasterizer (handles overlapping wing elements).
fn compute_yz_projected_area_mm2(
    tris: &[[[f64; 2]; 3]],
    min_yz: [f64; 2],
    max_yz: [f64; 2],
) -> f64 {
    const RES: usize = 512;
    let span_y = max_yz[0] - min_yz[0];
    let span_z = max_yz[1] - min_yz[1];
    if tris.is_empty()
        || span_y <= 0.0
        || span_z <= 0.0
        || !span_y.is_finite()
        || !span_z.is_finite()
    {
        return 0.0;
    }

    let mut bits = vec![0u64; (RES * RES) / 64];
    let inv_y = (RES as f64) / span_y;
    let inv_z = (RES as f64) / span_z;

    for tri in tris {
        let p0 = [
            (tri[0][0] - min_yz[0]) * inv_y,
            (tri[0][1] - min_yz[1]) * inv_z,
        ];
        let p1 = [
            (tri[1][0] - min_yz[0]) * inv_y,
            (tri[1][1] - min_yz[1]) * inv_z,
        ];
        let p2 = [
            (tri[2][0] - min_yz[0]) * inv_y,
            (tri[2][1] - min_yz[1]) * inv_z,
        ];

        let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
        if area2.abs() < 1e-12 {
            continue;
        }

        let x0 = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as usize;
        let x1 = p0[0].max(p1[0]).max(p2[0]).ceil().min((RES - 1) as f64) as usize;
        let y0 = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0) as usize;
        let y1 = p0[1].max(p1[1]).max(p2[1]).ceil().min((RES - 1) as f64) as usize;

        for gy in y0..=y1 {
            let py = gy as f64 + 0.5;
            for gx in x0..=x1 {
                let px = gx as f64 + 0.5;
                let w0 = (p1[0] - p0[0]) * (py - p0[1]) - (p1[1] - p0[1]) * (px - p0[0]);
                let w1 = (p2[0] - p1[0]) * (py - p1[1]) - (p2[1] - p1[1]) * (px - p1[0]);
                let w2 = (p0[0] - p2[0]) * (py - p2[1]) - (p0[1] - p2[1]) * (px - p2[0]);
                let inside = if area2 > 0.0 {
                    w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0
                } else {
                    w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0
                };
                if inside {
                    let idx = gy * RES + gx;
                    bits[idx >> 6] |= 1u64 << (idx & 63);
                }
            }
        }
    }

    let covered: u64 = bits.iter().map(|w| w.count_ones() as u64).sum();
    let cell_area = (span_y / RES as f64) * (span_z / RES as f64);
    (covered as f64) * cell_area
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::canon::canonicalize_and_sort;
    use crate::mesh::stl::{build_binary_stl_from_tris, parse_binary_stl};

    /// Build a closed 100mm x 100mm x 100mm cube (12 triangles, outward CCW normals).
    fn unit_cube_stl(side: f32) -> BinaryStl {
        let s = side;
        let v = [
            [0.0, 0.0, 0.0], // 0
            [s, 0.0, 0.0],   // 1
            [s, s, 0.0],     // 2
            [0.0, s, 0.0],   // 3
            [0.0, 0.0, s],   // 4
            [s, 0.0, s],     // 5
            [s, s, s],       // 6
            [0.0, s, s],     // 7
        ];
        let faces = [
            (0, 2, 1),
            (0, 3, 2), // -Z
            (4, 5, 6),
            (4, 6, 7), // +Z
            (0, 1, 5),
            (0, 5, 4), // -Y
            (2, 3, 7),
            (2, 7, 6), // +Y
            (0, 4, 7),
            (0, 7, 3), // -X
            (1, 2, 6),
            (1, 6, 5), // +X
        ];
        let tris: Vec<_> = faces
            .iter()
            .map(|&(a, b, c)| ([0.0, 0.0, 0.0], [v[a], v[b], v[c]], 0u16))
            .collect();
        let bytes = build_binary_stl_from_tris("cube", &tris, &[]);
        parse_binary_stl(&bytes).unwrap()
    }

    #[test]
    fn cube_semantic_meta_exact() {
        let stl = unit_cube_stl(100.0);
        let sorted = canonicalize_and_sort(&stl);
        let meta = compute_semantic_meta_from_canonical(&sorted);
        assert_eq!(meta.triangle_count, 12);
        assert_eq!(meta.vertex_count, 8);
        assert!(meta.watertight);
        assert!((meta.surface_area_mm2 - 60_000.0).abs() < 1e-3);
        assert!((meta.volume_cm3 - 1000.0).abs() < 1e-3);
        assert!((meta.frontal_area_m2 - 0.01).abs() < 1e-4);
    }
}
