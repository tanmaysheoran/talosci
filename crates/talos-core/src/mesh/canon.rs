//! Triangle canonicalization, parallel global sort, and `geom_hash`
//! (MESH_CODEC_PLAN.md §5.3–§5.5).

use rayon::prelude::*;

use crate::cas::Hash;
use crate::mesh::key::vertex_key_from_bits;
use crate::mesh::stl::BinaryStl;

pub const GEOM_HASH_CONTEXT: &str = "talosci mesh-cells-v1 geometry";

/// A single triangle after canonical left-rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanonicalTriangle {
    /// Canonical vertices `[a, b, c]` stored as raw IEEE-754 `u32` bit patterns.
    pub verts: [[u32; 3]; 3],
    /// Morton keys `[K(a), K(b), K(c)]`.
    pub keys: [u128; 3],
    /// Left rotation `r ∈ {0, 1, 2}` applied to the original file triangle.
    pub rot: u8,
    /// Original 0-based triangle index in the input STL.
    pub file_idx: u32,
}

/// Choose the canonical left rotation `r ∈ {0, 1, 2}` for triangle `(v0, v1, v2)`.
///
/// The canonical rotation minimizes `(K(a), K(b), K(c))` lexicographically; ties pick smallest `r`.
#[inline]
pub fn canonicalize_triangle(verts: [[u32; 3]; 3], file_idx: u32) -> CanonicalTriangle {
    let k0 = vertex_key_from_bits(verts[0]);
    let k1 = vertex_key_from_bits(verts[1]);
    let k2 = vertex_key_from_bits(verts[2]);

    let r0 = (k0, k1, k2);
    let r1 = (k1, k2, k0);
    let r2 = (k2, k0, k1);

    // Ties go to smallest r: compare strictly `<` when moving to higher r.
    if r1 < r0 && r1 <= r2 {
        CanonicalTriangle {
            verts: [verts[1], verts[2], verts[0]],
            keys: [k1, k2, k0],
            rot: 1,
            file_idx,
        }
    } else if r2 < r0 && r2 < r1 {
        CanonicalTriangle {
            verts: [verts[2], verts[0], verts[1]],
            keys: [k2, k0, k1],
            rot: 2,
            file_idx,
        }
    } else {
        CanonicalTriangle {
            verts,
            keys: [k0, k1, k2],
            rot: 0,
            file_idx,
        }
    }
}

/// Undo a canonical left rotation `r ∈ {0, 1, 2}` to recover original file vertex order.
#[inline]
pub fn unrotate_triangle(canon: [[u32; 3]; 3], rot: u8) -> [[u32; 3]; 3] {
    match rot {
        0 => canon,
        1 => [canon[2], canon[0], canon[1]],
        2 => [canon[1], canon[2], canon[0]],
        _ => unreachable!("rot must be 0, 1, or 2"),
    }
}

/// Check whether a canonical triangle `(a, b, c)` with keys `(ka, kb, kc)` is in valid canonical rotation.
#[inline]
pub fn is_canonical_rotation(keys: [u128; 3]) -> bool {
    let r0 = (keys[0], keys[1], keys[2]);
    let r1 = (keys[1], keys[2], keys[0]);
    let r2 = (keys[2], keys[0], keys[1]);
    r0 <= r1 && r0 <= r2
}

/// Canonicalize and deterministically sort all triangles in `stl`.
pub fn canonicalize_and_sort(stl: &BinaryStl) -> Vec<CanonicalTriangle> {
    let mut tris: Vec<CanonicalTriangle> = stl
        .vertices
        .par_iter()
        .enumerate()
        .map(|(idx, &v)| canonicalize_triangle(v, idx as u32))
        .collect();

    tris.par_sort_unstable_by(|a, b| {
        a.keys
            .cmp(&b.keys)
            .then_with(|| a.file_idx.cmp(&b.file_idx))
    });
    tris
}

/// Compute `geom_hash` over canonically sorted triangles (MESH_CODEC_PLAN.md §5.5).
pub fn compute_geom_hash(sorted_tris: &[CanonicalTriangle]) -> Hash {
    let mut hasher = blake3::Hasher::new_derive_key(GEOM_HASH_CONTEXT);
    let mut buf = [0u8; 36];
    for t in sorted_tris {
        buf[0..4].copy_from_slice(&t.verts[0][0].to_le_bytes());
        buf[4..8].copy_from_slice(&t.verts[0][1].to_le_bytes());
        buf[8..12].copy_from_slice(&t.verts[0][2].to_le_bytes());
        buf[12..16].copy_from_slice(&t.verts[1][0].to_le_bytes());
        buf[16..20].copy_from_slice(&t.verts[1][1].to_le_bytes());
        buf[20..24].copy_from_slice(&t.verts[1][2].to_le_bytes());
        buf[24..28].copy_from_slice(&t.verts[2][0].to_le_bytes());
        buf[28..32].copy_from_slice(&t.verts[2][1].to_le_bytes());
        buf[32..36].copy_from_slice(&t.verts[2][2].to_le_bytes());
        hasher.update(&buf);
    }
    Hash(*hasher.finalize().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_ties_and_unrotate() {
        let a = [0.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()];
        let b = [1.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()];
        let c = [2.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()];

        // All 3 equal -> tie picks r = 0
        let t_eq = canonicalize_triangle([b, b, b], 0);
        assert_eq!(t_eq.rot, 0);
        assert_eq!(unrotate_triangle(t_eq.verts, t_eq.rot), [b, b, b]);

        // Two equal minimums: (a, b, a) -> rotations:
        // r=0: (a, b, a), r=1: (b, a, a), r=2: (a, a, b) -> r=2 is smallest!
        let t_two = canonicalize_triangle([a, b, a], 0);
        assert_eq!(t_two.rot, 2);
        assert_eq!(t_two.verts, [a, a, b]);
        assert_eq!(unrotate_triangle(t_two.verts, t_two.rot), [a, b, a]);

        // Distinct vertices in all 3 rotations -> identical canonical verts
        let c0 = canonicalize_triangle([a, b, c], 0);
        let c1 = canonicalize_triangle([b, c, a], 1);
        let c2 = canonicalize_triangle([c, a, b], 2);
        assert_eq!(c0.verts, [a, b, c]);
        assert_eq!(c0.rot, 0);
        assert_eq!(c1.verts, [a, b, c]);
        assert_eq!(c1.rot, 2);
        assert_eq!(c2.verts, [a, b, c]);
        assert_eq!(c2.rot, 1);

        assert_eq!(unrotate_triangle(c0.verts, c0.rot), [a, b, c]);
        assert_eq!(unrotate_triangle(c1.verts, c1.rot), [b, c, a]);
        assert_eq!(unrotate_triangle(c2.verts, c2.rot), [c, a, b]);
    }
}
