//! Deterministic IEEE-754 scalar normal predictors (MESH_CODEC_PLAN.md §8).
//!
//! No `mul_add`, no fast-math, no SIMD reordering — guarantees bit-identical
//! predictions across x86-64 and ARM64 (Linux, macOS, Windows).

use rayon::prelude::*;

use crate::error::{Result, TalosError};
use crate::mesh::stl::BinaryStl;

pub const PREDICTOR_ZERO: u8 = 0;
pub const PREDICTOR_CROSS_F32: u8 = 1;
pub const PREDICTOR_CROSS_F64: u8 = 2;

/// Predict the binary STL normal bits for triangle vertices in **original file order** `(v0, v1, v2)`.
#[inline]
pub fn predict_normal(predictor: u8, file_verts: [[u32; 3]; 3]) -> Result<[u32; 3]> {
    match predictor {
        PREDICTOR_ZERO => Ok([0u32, 0u32, 0u32]),
        PREDICTOR_CROSS_F32 => Ok(predict_cross_f32(file_verts)),
        PREDICTOR_CROSS_F64 => Ok(predict_cross_f64(file_verts)),
        other => Err(TalosError::MeshCodec(format!(
            "unsupported normal predictor id {other}"
        ))),
    }
}

/// Predictor 1 (`cross-f32`): strict scalar IEEE-754 `f32` evaluation order per §8.
#[inline]
pub fn predict_cross_f32(v: [[u32; 3]; 3]) -> [u32; 3] {
    let v0x = f32::from_bits(v[0][0]);
    let v0y = f32::from_bits(v[0][1]);
    let v0z = f32::from_bits(v[0][2]);

    let v1x = f32::from_bits(v[1][0]);
    let v1y = f32::from_bits(v[1][1]);
    let v1z = f32::from_bits(v[1][2]);

    let v2x = f32::from_bits(v[2][0]);
    let v2y = f32::from_bits(v[2][1]);
    let v2z = f32::from_bits(v[2][2]);

    let e1x = v1x - v0x;
    let e1y = v1y - v0y;
    let e1z = v1z - v0z;

    let e2x = v2x - v0x;
    let e2y = v2y - v0y;
    let e2z = v2z - v0z;

    let cx = (e1y * e2z) - (e1z * e2y);
    let cy = (e1z * e2x) - (e1x * e2z);
    let cz = (e1x * e2y) - (e1y * e2x);

    let len = (((cx * cx) + (cy * cy)) + (cz * cz)).sqrt();
    if len == 0.0 || !len.is_finite() {
        [0u32, 0u32, 0u32]
    } else {
        [
            (cx / len).to_bits(),
            (cy / len).to_bits(),
            (cz / len).to_bits(),
        ]
    }
}

/// Predictor 2 (`cross-f64`): vertices widened exactly to `f64`, strict IEEE-754 `f64` order, rounded to `f32`.
#[inline]
pub fn predict_cross_f64(v: [[u32; 3]; 3]) -> [u32; 3] {
    let v0x = f32::from_bits(v[0][0]) as f64;
    let v0y = f32::from_bits(v[0][1]) as f64;
    let v0z = f32::from_bits(v[0][2]) as f64;

    let v1x = f32::from_bits(v[1][0]) as f64;
    let v1y = f32::from_bits(v[1][1]) as f64;
    let v1z = f32::from_bits(v[1][2]) as f64;

    let v2x = f32::from_bits(v[2][0]) as f64;
    let v2y = f32::from_bits(v[2][1]) as f64;
    let v2z = f32::from_bits(v[2][2]) as f64;

    let e1x = v1x - v0x;
    let e1y = v1y - v0y;
    let e1z = v1z - v0z;

    let e2x = v2x - v0x;
    let e2y = v2y - v0y;
    let e2z = v2z - v0z;

    let cx = (e1y * e2z) - (e1z * e2y);
    let cy = (e1z * e2x) - (e1x * e2z);
    let cz = (e1x * e2y) - (e1y * e2x);

    let len = (((cx * cx) + (cy * cy)) + (cz * cz)).sqrt();
    if len == 0.0 || !len.is_finite() {
        [0u32, 0u32, 0u32]
    } else {
        [
            ((cx / len) as f32).to_bits(),
            ((cy / len) as f32).to_bits(),
            ((cz / len) as f32).to_bits(),
        ]
    }
}

/// Evaluate predictors 0, 1, 2 across the whole file and pick the one with the most exact
/// zero-residual triangles (ties go to the lowest predictor ID).
pub fn choose_best_predictor(stl: &BinaryStl) -> u8 {
    let (hits0, hits1, hits2) = stl
        .vertices
        .par_iter()
        .zip(stl.normals.par_iter())
        .fold(
            || (0usize, 0usize, 0usize),
            |(mut h0, mut h1, mut h2), (&verts, &stored)| {
                if stored == [0u32, 0u32, 0u32] {
                    h0 += 1;
                }
                if predict_cross_f32(verts) == stored {
                    h1 += 1;
                }
                if predict_cross_f64(verts) == stored {
                    h2 += 1;
                }
                (h0, h1, h2)
            },
        )
        .reduce(|| (0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));

    let mut best_id = PREDICTOR_ZERO;
    let mut best_hits = hits0;
    if hits1 > best_hits {
        best_id = PREDICTOR_CROSS_F32;
        best_hits = hits1;
    }
    if hits2 > best_hits {
        best_id = PREDICTOR_CROSS_F64;
    }
    best_id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predictors_hand_computed_and_degenerate() {
        let tri = [
            [0.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()],
            [1.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()],
            [0.0f32.to_bits(), 1.0f32.to_bits(), 0.0f32.to_bits()],
        ];
        assert_eq!(predict_normal(0, tri).unwrap(), [0, 0, 0]);
        assert_eq!(
            predict_normal(1, tri).unwrap(),
            [0.0f32.to_bits(), 0.0f32.to_bits(), 1.0f32.to_bits()]
        );
        assert_eq!(
            predict_normal(2, tri).unwrap(),
            [0.0f32.to_bits(), 0.0f32.to_bits(), 1.0f32.to_bits()]
        );

        // Degenerate collinear triangle -> (+0.0, +0.0, +0.0)
        let degen = [
            [0.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()],
            [1.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()],
            [2.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()],
        ];
        assert_eq!(predict_cross_f32(degen), [0, 0, 0]);
        assert_eq!(predict_cross_f64(degen), [0, 0, 0]);
    }
}
