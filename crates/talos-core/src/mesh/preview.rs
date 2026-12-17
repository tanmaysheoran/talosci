//! Low-resolution UI preview decoder (on-the-fly spatial voxel clustering directly from
//! `mesh-cells-v1` GEOM cells — zero extra storage, never touches AUX/ORD/HEAD, and keeps
//! the byte-exact full artifact untouched for simulation workflows).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::cas::{ChunkSource, Layout, LayoutBody};
use crate::error::{Result, TalosError};
use crate::mesh::cell::decode_cell_geom;
use crate::mesh::stl::parse_binary_stl;
use crate::mesh::ugrid;

/// Lightweight indexed triangle mesh ready for direct Three.js `BufferGeometry` upload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewMesh {
    pub original_triangle_count: u32,
    pub preview_triangle_count: u32,
    pub vertex_count: u32,
    pub decimated: bool,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    /// Flat `[x0, y0, z0, x1, y1, z1, ...]` vertex coordinates.
    pub positions: Vec<f32>,
    /// Flat `[i0, i1, i2, ...]` triangle indices into `positions`.
    pub indices: Vec<u32>,
    /// Flat `[nx0, ny0, nz0, ...]` smooth vertex normals.
    pub normals: Vec<f32>,
}

/// Decode a reduced-resolution preview mesh targeting at most `max_triangles`.
///
/// For `mesh-cells-v1` layouts, reads **only** the `GEOM` cell chunks (skipping `AUX`, `ORD`,
/// and `HEAD` completely) and applies spatial voxel vertex clustering when
/// `triangle_count > max_triangles`. Falls back seamlessly to `raw-cdc` binary STL layouts.
/// `ugrid-v1` layouts preview their boundary surface only.
pub fn decode_preview<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    max_triangles: u32,
) -> Result<PreviewMesh> {
    let target = max_triangles.max(12);

    match &layout.body {
        LayoutBody::MeshCellsV1 {
            triangle_count,
            cells,
            ..
        } => {
            let mut global_min = [f32::INFINITY; 3];
            let mut global_max = [f32::NEG_INFINITY; 3];
            for c in cells {
                for a in 0..3 {
                    if c.bbox_min[a].is_finite() {
                        global_min[a] = global_min[a].min(c.bbox_min[a]);
                    }
                    if c.bbox_max[a].is_finite() {
                        global_max[a] = global_max[a].max(c.bbox_max[a]);
                    }
                }
            }
            for a in 0..3 {
                if !global_min[a].is_finite() {
                    global_min[a] = 0.0;
                    global_max[a] = 0.0;
                }
            }

            if *triangle_count <= target {
                // Full welded GEOM directly without decimation (still skips AUX/ORD/HEAD!).
                return build_exact_geom_preview(
                    cells,
                    *triangle_count,
                    global_min,
                    global_max,
                    source,
                );
            }

            // Spatial voxel vertex clustering directly over GEOM cells.
            build_voxel_clustered_preview(
                cells,
                *triangle_count,
                target,
                global_min,
                global_max,
                source,
            )
        }
        LayoutBody::PolyMeshDeltaV1 { .. } => Err(TalosError::MeshCodec(
            "preview is unavailable for OpenFOAM polyMesh layouts".into(),
        )),
        LayoutBody::UgridV1 { grid, .. } => {
            let tris = ugrid::boundary_triangles(layout, source)?;
            let mut bmin = [f32::INFINITY; 3];
            let mut bmax = [f32::NEG_INFINITY; 3];
            for point in tris.iter().flatten() {
                for a in 0..3 {
                    bmin[a] = bmin[a].min(point[a]);
                    bmax[a] = bmax[a].max(point[a]);
                }
            }
            let count = grid.triangles + 2 * grid.quads;
            cluster_triangle_soup(&tris, count, target, bmin, bmax)
        }
        LayoutBody::RawCdc { chunks } => {
            let raw = source.get_stream(chunks)?;
            // The STL length check tolerates trailing bytes, so it can accept a UGRID.
            if ugrid::looks_like_ugrid(&raw) {
                return Err(TalosError::MeshCodec(
                    "preview is unavailable for UGRID files stored as raw-cdc".into(),
                ));
            }
            let stl = parse_binary_stl(&raw)?;
            let n = stl.declared_count;
            let mut bmin = [f32::INFINITY; 3];
            let mut bmax = [f32::NEG_INFINITY; 3];
            let mut raw_tris = Vec::with_capacity(stl.vertices.len());
            for tri in &stl.vertices {
                let mut pts = [[0.0f32; 3]; 3];
                let mut finite = true;
                for i in 0..3 {
                    for a in 0..3 {
                        let f = f32::from_bits(tri[i][a]);
                        if !f.is_finite() {
                            finite = false;
                        } else {
                            bmin[a] = bmin[a].min(f);
                            bmax[a] = bmax[a].max(f);
                        }
                        pts[i][a] = f;
                    }
                }
                if finite {
                    raw_tris.push(pts);
                }
            }
            for a in 0..3 {
                if !bmin[a].is_finite() {
                    bmin[a] = 0.0;
                    bmax[a] = 0.0;
                }
            }
            cluster_triangle_soup(&raw_tris, n, target, bmin, bmax)
        }
    }
}

fn build_exact_geom_preview<S: ChunkSource + ?Sized>(
    cells: &[crate::cas::CellLayoutEntry],
    original_tris: u32,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    source: &S,
) -> Result<PreviewMesh> {
    let mut vert_map: HashMap<[u32; 3], u32> = HashMap::new();
    let mut positions: Vec<f32> = Vec::new();
    let mut indices: Vec<u32> = Vec::with_capacity(original_tris as usize * 3);

    for cell in cells {
        let blob = source.get(&cell.geom)?;
        let dec = decode_cell_geom(&blob)?;
        let mut local_to_global = Vec::with_capacity(dec.vertices.len());
        for &vbits in &dec.vertices {
            let gid = *vert_map.entry(vbits).or_insert_with(|| {
                let id = (positions.len() / 3) as u32;
                let x = f32::from_bits(vbits[0]);
                let y = f32::from_bits(vbits[1]);
                let z = f32::from_bits(vbits[2]);
                positions.push(if x.is_finite() { x } else { 0.0 });
                positions.push(if y.is_finite() { y } else { 0.0 });
                positions.push(if z.is_finite() { z } else { 0.0 });
                id
            });
            local_to_global.push(gid);
        }
        for &[i0, i1, i2] in &dec.triangles {
            indices.push(local_to_global[i0 as usize]);
            indices.push(local_to_global[i1 as usize]);
            indices.push(local_to_global[i2 as usize]);
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    Ok(PreviewMesh {
        original_triangle_count: original_tris,
        preview_triangle_count: (indices.len() / 3) as u32,
        vertex_count: (positions.len() / 3) as u32,
        decimated: false,
        bbox_min,
        bbox_max,
        positions,
        indices,
        normals,
    })
}

fn build_voxel_clustered_preview<S: ChunkSource + ?Sized>(
    cells: &[crate::cas::CellLayoutEntry],
    original_tris: u32,
    target_triangles: u32,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    source: &S,
) -> Result<PreviewMesh> {
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::with_capacity(original_tris as usize);
    for cell in cells {
        let blob = source.get(&cell.geom)?;
        let dec = decode_cell_geom(&blob)?;
        for &[i0, i1, i2] in &dec.triangles {
            let v0 = dec.vertices[i0 as usize];
            let v1 = dec.vertices[i1 as usize];
            let v2 = dec.vertices[i2 as usize];
            let p0 = [
                f32::from_bits(v0[0]),
                f32::from_bits(v0[1]),
                f32::from_bits(v0[2]),
            ];
            let p1 = [
                f32::from_bits(v1[0]),
                f32::from_bits(v1[1]),
                f32::from_bits(v1[2]),
            ];
            let p2 = [
                f32::from_bits(v2[0]),
                f32::from_bits(v2[1]),
                f32::from_bits(v2[2]),
            ];
            if p0.iter().all(|f| f.is_finite())
                && p1.iter().all(|f| f.is_finite())
                && p2.iter().all(|f| f.is_finite())
            {
                tris.push([p0, p1, p2]);
            }
        }
    }
    cluster_triangle_soup(&tris, original_tris, target_triangles, bbox_min, bbox_max)
}

fn cluster_triangle_soup(
    tris: &[[[f32; 3]; 3]],
    original_tris: u32,
    target_triangles: u32,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
) -> Result<PreviewMesh> {
    let extents = [
        (bbox_max[0] - bbox_min[0]).max(1e-6),
        (bbox_max[1] - bbox_min[1]).max(1e-6),
        (bbox_max[2] - bbox_min[2]).max(1e-6),
    ];
    let max_extent = extents[0].max(extents[1]).max(extents[2]);

    // Choose initial grid resolution along the longest axis; tighten if output exceeds target_triangles.
    // On a 2D manifold surface, occupied voxels scale roughly as O(res^2) and triangles ~ 2 * vertices.
    let mut res = ((target_triangles as f64 / 2.0).sqrt().round() as u32).clamp(8, 512);

    let mut best_positions = Vec::new();
    let mut best_indices = Vec::new();

    for _attempt in 0..6 {
        let cell_size = max_extent / (res as f32);
        let inv_cell = 1.0 / cell_size;

        // Accumulate centroid per occupied voxel key `(ix, iy, iz)` packed into u64 (20 bits each).
        let mut voxel_accum: HashMap<u64, ([f64; 3], u32, u32)> = HashMap::new();
        let mut next_vid: u32 = 0;

        let quantize = |p: [f32; 3],
                        accum: &mut HashMap<u64, ([f64; 3], u32, u32)>,
                        next_id: &mut u32|
         -> u32 {
            let ix = (((p[0] - bbox_min[0]) * inv_cell)
                .floor()
                .clamp(0.0, 1_048_575.0)) as u64;
            let iy = (((p[1] - bbox_min[1]) * inv_cell)
                .floor()
                .clamp(0.0, 1_048_575.0)) as u64;
            let iz = (((p[2] - bbox_min[2]) * inv_cell)
                .floor()
                .clamp(0.0, 1_048_575.0)) as u64;
            let key = (ix << 40) | (iy << 20) | iz;
            let entry = accum.entry(key).or_insert_with(|| {
                let id = *next_id;
                *next_id += 1;
                ([0.0, 0.0, 0.0], 0, id)
            });
            entry.0[0] += p[0] as f64;
            entry.0[1] += p[1] as f64;
            entry.0[2] += p[2] as f64;
            entry.1 += 1;
            entry.2
        };

        let mut seen_tris: HashSet<[u32; 3]> = HashSet::new();
        let mut indices: Vec<u32> = Vec::new();

        for tri in tris {
            let q0 = quantize(tri[0], &mut voxel_accum, &mut next_vid);
            let q1 = quantize(tri[1], &mut voxel_accum, &mut next_vid);
            let q2 = quantize(tri[2], &mut voxel_accum, &mut next_vid);
            if q0 == q1 || q1 == q2 || q2 == q0 {
                continue;
            }
            // Canonicalize cyclic rotation for dedup while preserving winding.
            let key = if q0 < q1 && q0 < q2 {
                [q0, q1, q2]
            } else if q1 < q0 && q1 < q2 {
                [q1, q2, q0]
            } else {
                [q2, q0, q1]
            };
            if seen_tris.insert(key) {
                indices.push(q0);
                indices.push(q1);
                indices.push(q2);
            }
        }

        let mut positions = vec![0.0f32; (next_vid as usize) * 3];
        for (sum, count, id) in voxel_accum.values() {
            let c = (*count as f64).max(1.0);
            let base = (*id as usize) * 3;
            positions[base] = (sum[0] / c) as f32;
            positions[base + 1] = (sum[1] / c) as f32;
            positions[base + 2] = (sum[2] / c) as f32;
        }

        let out_tris = (indices.len() / 3) as u32;
        best_positions = positions;
        best_indices = indices;

        if out_tris <= target_triangles || res <= 4 {
            break;
        }
        // Coarsen voxel grid smoothly toward target_triangles
        let scale = ((target_triangles as f64) / (out_tris as f64))
            .sqrt()
            .clamp(0.4, 0.85);
        res = ((res as f64 * scale).floor() as u32).max(4);
    }

    if best_indices.is_empty() && !tris.is_empty() {
        return Err(TalosError::MeshCodec(
            "preview decimation collapsed all triangles".into(),
        ));
    }

    let normals = compute_smooth_normals(&best_positions, &best_indices);
    Ok(PreviewMesh {
        original_triangle_count: original_tris,
        preview_triangle_count: (best_indices.len() / 3) as u32,
        vertex_count: (best_positions.len() / 3) as u32,
        decimated: (best_indices.len() / 3) as u32 != original_tris,
        bbox_min,
        bbox_max,
        positions: best_positions,
        indices: best_indices,
        normals,
    })
}

fn compute_smooth_normals(positions: &[f32], indices: &[u32]) -> Vec<f32> {
    let mut normals = vec![0.0f32; positions.len()];
    for tri in indices.chunks_exact(3) {
        let i0 = (tri[0] as usize) * 3;
        let i1 = (tri[1] as usize) * 3;
        let i2 = (tri[2] as usize) * 3;
        let e1 = [
            positions[i1] - positions[i0],
            positions[i1 + 1] - positions[i0 + 1],
            positions[i1 + 2] - positions[i0 + 2],
        ];
        let e2 = [
            positions[i2] - positions[i0],
            positions[i2 + 1] - positions[i0 + 1],
            positions[i2 + 2] - positions[i0 + 2],
        ];
        let nx = e1[1] * e2[2] - e1[2] * e2[1];
        let ny = e1[2] * e2[0] - e1[0] * e2[2];
        let nz = e1[0] * e2[1] - e1[1] * e2[0];
        for idx in [i0, i1, i2] {
            normals[idx] += nx;
            normals[idx + 1] += ny;
            normals[idx + 2] += nz;
        }
    }
    for n in normals.chunks_exact_mut(3) {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-12 && len.is_finite() {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        } else {
            n[0] = 0.0;
            n[1] = 0.0;
            n[2] = 1.0;
        }
    }
    normals
}
