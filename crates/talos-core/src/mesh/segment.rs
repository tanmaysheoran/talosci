//! Content-defined spatial segmentation into cells (MESH_CODEC_PLAN.md §6).

use std::ops::Range;

use crate::mesh::canon::CanonicalTriangle;
use crate::mesh::key::ord_bits;

pub const BOUNDARY_HASH_CONTEXT: &str = "talosci mesh-cells-v1 boundary";

/// Frozen segmentation constants for `mesh-cells-v1`.
pub const MIN_TRIS: usize = 1024;
pub const MASK: u64 = 0x7FF; // 11 bits -> natural cut probability 1/2048 per anchor group
pub const MAX_TRIS: usize = 16384;

/// Deterministic boundary hash `H(a)` for a group with anchor vertex `a` (raw `u32` bit patterns).
#[inline]
pub fn anchor_boundary_hash(anchor: [u32; 3]) -> u64 {
    let mut material = [0u8; 12];
    material[0..4].copy_from_slice(&ord_bits(anchor[0]).to_le_bytes());
    material[4..8].copy_from_slice(&ord_bits(anchor[1]).to_le_bytes());
    material[8..12].copy_from_slice(&ord_bits(anchor[2]).to_le_bytes());
    let digest = blake3::derive_key(BOUNDARY_HASH_CONTEXT, &material);
    u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ])
}

/// Segment canonically sorted triangles into disjoint index ranges (cells) per §6.
pub fn segment_into_cells(sorted_tris: &[CanonicalTriangle]) -> Vec<Range<usize>> {
    if sorted_tris.is_empty() {
        return Vec::new();
    }

    let mut cells: Vec<Range<usize>> = Vec::new();
    let mut cell_start: usize = 0;
    let mut cell_len: usize = 0;

    let n = sorted_tris.len();
    let mut g_start = 0usize;

    while g_start < n {
        let anchor_key = sorted_tris[g_start].keys[0];
        let anchor_verts = sorted_tris[g_start].verts[0];
        let mut g_end = g_start + 1;
        while g_end < n && sorted_tris[g_end].keys[0] == anchor_key {
            g_end += 1;
        }
        let group_len = g_end - g_start;

        // Rule 1: if cell is non-empty and adding the group would exceed MAX_TRIS, close cell first.
        if cell_len > 0 && cell_len + group_len > MAX_TRIS {
            cells.push(cell_start..g_start);
            cell_start = g_start;
            cell_len = 0;
        } else if cell_len >= MIN_TRIS && (anchor_boundary_hash(anchor_verts) & MASK) == 0 {
            // Rule 2: natural content-defined boundary cut.
            cells.push(cell_start..g_start);
            cell_start = g_start;
            cell_len = 0;
        }

        // Rule 3: add the group; if a single group > MAX_TRIS, split into consecutive MAX_TRIS pieces.
        if group_len > MAX_TRIS {
            let mut pos = g_start;
            while pos < g_end {
                let end = (pos + MAX_TRIS).min(g_end);
                if end - pos == MAX_TRIS {
                    cells.push(pos..end);
                    pos = end;
                    cell_start = pos;
                    cell_len = 0;
                } else {
                    cell_start = pos;
                    cell_len = end - pos;
                    pos = end;
                }
            }
        } else {
            cell_len += group_len;
        }

        g_start = g_end;
    }

    if cell_len > 0 {
        cells.push(cell_start..n);
    }

    cells
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::canon::canonicalize_triangle;

    #[test]
    fn segment_covers_all_triangles_and_respects_max_tris() {
        // Construct a single oversized anchor group (> MAX_TRIS) plus regular groups.
        let mut tris = Vec::with_capacity(MAX_TRIS + 500);
        let a = [0.0f32.to_bits(); 3];
        for i in 0..(MAX_TRIS + 500) {
            let b = [(i as f32).to_bits(), 1.0f32.to_bits(), 0.0f32.to_bits()];
            let c = [(i as f32).to_bits(), 2.0f32.to_bits(), 0.0f32.to_bits()];
            tris.push(canonicalize_triangle([a, b, c], i as u32));
        }
        tris.sort_by(|x, y| {
            x.keys
                .cmp(&y.keys)
                .then_with(|| x.file_idx.cmp(&y.file_idx))
        });

        let cells = segment_into_cells(&tris);
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].len(), MAX_TRIS);
        assert_eq!(cells[1].len(), 500);
        assert_eq!(cells[0].end, cells[1].start);
        assert_eq!(cells[1].end, tris.len());
    }
}
