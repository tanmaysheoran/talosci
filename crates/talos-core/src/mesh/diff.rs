//! Cell-level and triangle-level exact multiset diff for `mesh-cells-v1` layouts
//! (MESH_CODEC_PLAN.md §10.4).

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::cas::{CellLayoutEntry, ChunkSource, Hash, Layout, LayoutBody};
use crate::error::{Result, TalosError};
use crate::mesh::cell::decode_cell_geom;
use crate::mesh::key::vertex_key_from_bits;

/// A canonical triangle represented by raw bit patterns + precomputed Morton keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffTriangle {
    pub verts: [[u32; 3]; 3],
    pub keys: [u128; 3],
}

impl DiffTriangle {
    pub fn as_f32(&self) -> [[f32; 3]; 3] {
        [
            [
                f32::from_bits(self.verts[0][0]),
                f32::from_bits(self.verts[0][1]),
                f32::from_bits(self.verts[0][2]),
            ],
            [
                f32::from_bits(self.verts[1][0]),
                f32::from_bits(self.verts[1][1]),
                f32::from_bits(self.verts[1][2]),
            ],
            [
                f32::from_bits(self.verts[2][0]),
                f32::from_bits(self.verts[2][1]),
                f32::from_bits(self.verts[2][2]),
            ],
        ]
    }
}

/// Summary of what presentation metadata changed when `geom_hash` is identical but `content_hash` differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PresentationDelta {
    pub header_changed: bool,
    pub order_changed: bool,
    pub normals_or_attrs_changed: bool,
}

/// Result of cell-level geometric set diff between two `mesh-cells-v1` layouts.
#[derive(Debug, Clone)]
pub struct CellMeshDiff {
    pub geometry_identical: bool,
    pub presentation_delta: Option<PresentationDelta>,
    pub cells_a: usize,
    pub cells_b: usize,
    pub cells_reused: usize,
    pub cells_decoded_a: usize,
    pub cells_decoded_b: usize,
    pub cell_reuse_ratio: f64,
    pub geom_bytes_reused: u64,
    pub geom_bytes_total_b: u64,
    pub removed: Vec<DiffTriangle>,
    pub added: Vec<DiffTriangle>,
    pub change_bbox_min: Option<[f32; 3]>,
    pub change_bbox_max: Option<[f32; 3]>,
}

/// Compute exact cell-level & triangle-level multiset diff between two `mesh-cells-v1` layouts.
///
/// Only decodes GEOM cells whose chunk hash is NOT shared between `layout_a` and `layout_b`.
pub fn diff_mesh_layouts<S: ChunkSource + ?Sized>(
    layout_a: &Layout,
    layout_b: &Layout,
    source: &S,
) -> Result<CellMeshDiff> {
    let (geom_hash_a, head_a, aux_a, ord_a, cells_a) = match &layout_a.body {
        LayoutBody::MeshCellsV1 {
            geom_hash,
            head,
            aux,
            ord,
            cells,
            ..
        } => (geom_hash, head, aux, ord, cells),
        _ => {
            return Err(TalosError::MeshCodec(
                "layout A is not mesh-cells-v1".into(),
            ));
        }
    };
    let (geom_hash_b, head_b, aux_b, ord_b, cells_b) = match &layout_b.body {
        LayoutBody::MeshCellsV1 {
            geom_hash,
            head,
            aux,
            ord,
            cells,
            ..
        } => (geom_hash, head, aux, ord, cells),
        _ => {
            return Err(TalosError::MeshCodec(
                "layout B is not mesh-cells-v1".into(),
            ));
        }
    };

    let geom_bytes_total_b: u64 = cells_b.iter().map(|c| c.geom_size).sum();

    // Fast path: identical geom_hash -> geometry identical, zero cells decoded!
    if geom_hash_a == geom_hash_b {
        let presentation_delta = if layout_a.content_hash != layout_b.content_hash {
            Some(PresentationDelta {
                header_changed: head_a.hash != head_b.hash,
                order_changed: ord_a != ord_b,
                normals_or_attrs_changed: aux_a != aux_b,
            })
        } else {
            None
        };
        return Ok(CellMeshDiff {
            geometry_identical: true,
            presentation_delta,
            cells_a: cells_a.len(),
            cells_b: cells_b.len(),
            cells_reused: cells_b.len(),
            cells_decoded_a: 0,
            cells_decoded_b: 0,
            cell_reuse_ratio: 1.0,
            geom_bytes_reused: geom_bytes_total_b,
            geom_bytes_total_b,
            removed: Vec::new(),
            added: Vec::new(),
            change_bbox_min: None,
            change_bbox_max: None,
        });
    }

    // Multiset match of GEOM chunk hashes between A and B.
    let mut counts_a: HashMap<Hash, usize> = HashMap::with_capacity(cells_a.len());
    for c in cells_a {
        *counts_a.entry(c.geom).or_insert(0) += 1;
    }

    let mut only_b: Vec<&CellLayoutEntry> = Vec::new();
    let mut cells_reused = 0usize;
    let mut geom_bytes_reused = 0u64;

    for c in cells_b {
        if let Some(cnt) = counts_a.get_mut(&c.geom) {
            if *cnt > 0 {
                *cnt -= 1;
                cells_reused += 1;
                geom_bytes_reused += c.geom_size;
                continue;
            }
        }
        only_b.push(c);
    }

    let mut only_a: Vec<&CellLayoutEntry> = Vec::new();
    for c in cells_a {
        if let Some(cnt) = counts_a.get_mut(&c.geom) {
            if *cnt > 0 {
                *cnt -= 1;
                only_a.push(c);
            }
        }
    }

    // Decode ONLY the differing cells!
    let mut tris_a = decode_cells_sorted(&only_a, source)?;
    let mut tris_b = decode_cells_sorted(&only_b, source)?;

    // Merge-join the sorted canonical triangle lists to extract exact multiset diff.
    tris_a.sort_unstable_by_key(|t| t.keys);
    tris_b.sort_unstable_by_key(|t| t.keys);

    let mut removed = Vec::new();
    let mut added = Vec::new();
    let (mut ia, mut ib) = (0usize, 0usize);
    while ia < tris_a.len() && ib < tris_b.len() {
        match tris_a[ia].keys.cmp(&tris_b[ib].keys) {
            Ordering::Equal => {
                ia += 1;
                ib += 1;
            }
            Ordering::Less => {
                removed.push(tris_a[ia]);
                ia += 1;
            }
            Ordering::Greater => {
                added.push(tris_b[ib]);
                ib += 1;
            }
        }
    }
    removed.extend_from_slice(&tris_a[ia..]);
    added.extend_from_slice(&tris_b[ib..]);

    let (change_bbox_min, change_bbox_max) = compute_change_bbox(&removed, &added);
    let cell_reuse_ratio = if cells_b.is_empty() {
        1.0
    } else {
        (cells_reused as f64) / (cells_b.len() as f64)
    };

    Ok(CellMeshDiff {
        geometry_identical: removed.is_empty() && added.is_empty(),
        presentation_delta: None,
        cells_a: cells_a.len(),
        cells_b: cells_b.len(),
        cells_reused,
        cells_decoded_a: only_a.len(),
        cells_decoded_b: only_b.len(),
        cell_reuse_ratio,
        geom_bytes_reused,
        geom_bytes_total_b,
        removed,
        added,
        change_bbox_min,
        change_bbox_max,
    })
}

fn decode_cells_sorted<S: ChunkSource + ?Sized>(
    cells: &[&CellLayoutEntry],
    source: &S,
) -> Result<Vec<DiffTriangle>> {
    let cap: usize = cells.iter().map(|c| c.tri_count as usize).sum();
    let mut out = Vec::with_capacity(cap);
    for c in cells {
        let blob = source.get(&c.geom)?;
        let dec = decode_cell_geom(&blob)?;
        let vkeys: Vec<u128> = dec
            .vertices
            .iter()
            .map(|&v| vertex_key_from_bits(v))
            .collect();
        for &[i0, i1, i2] in &dec.triangles {
            out.push(DiffTriangle {
                verts: [
                    dec.vertices[i0 as usize],
                    dec.vertices[i1 as usize],
                    dec.vertices[i2 as usize],
                ],
                keys: [vkeys[i0 as usize], vkeys[i1 as usize], vkeys[i2 as usize]],
            });
        }
    }
    Ok(out)
}

fn compute_change_bbox(
    removed: &[DiffTriangle],
    added: &[DiffTriangle],
) -> (Option<[f32; 3]>, Option<[f32; 3]>) {
    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    let mut any = false;
    for t in removed.iter().chain(added.iter()) {
        for v in t.as_f32() {
            if v[0].is_finite() && v[1].is_finite() && v[2].is_finite() {
                any = true;
                for a in 0..3 {
                    bmin[a] = bmin[a].min(v[a]);
                    bmax[a] = bmax[a].max(v[a]);
                }
            }
        }
    }
    if any {
        (Some(bmin), Some(bmax))
    } else {
        (None, None)
    }
}
