//! GEOM blob (`"TMCG"`) encoder and hardened decoder (MESH_CODEC_PLAN.md §7.1 & §9.3).

use crate::cas::canon_f32;
use crate::error::{Result, TalosError};
use crate::mesh::bits::{
    byte_shuffle_u32, byte_unshuffle_u32, decode_varint, encode_varint, zigzag_decode_i32,
    zigzag_decode_i64, zigzag_encode_i32, zigzag_encode_i64,
};
use crate::mesh::canon::{is_canonical_rotation, CanonicalTriangle};
use crate::mesh::key::{ord_bits, unord_bits, vertex_key_from_bits};

pub const GEOM_MAGIC: &[u8; 4] = b"TMCG";
pub const GEOM_VERSION: u8 = 1;

/// Encoded GEOM blob plus metadata summary for `CellLayoutEntry`.
#[derive(Debug, Clone)]
pub struct EncodedCellGeom {
    pub bytes: Vec<u8>,
    pub tri_count: u32,
    pub vert_count: u32,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
}

/// Decoded GEOM blob (indexed welded vertices + canonical triangle indices).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCellGeom {
    /// Unique vertices sorted strictly ascending by `K(v)`, stored as raw `u32` bit patterns.
    pub vertices: Vec<[u32; 3]>,
    /// Canonical triangles as indices `[i0, i1, i2]` into `vertices`.
    pub triangles: Vec<[u32; 3]>,
}

/// Encode a slice of canonically sorted triangles belonging to one cell into a `"TMCG"` blob.
pub fn encode_cell_geom(cell_tris: &[CanonicalTriangle]) -> Result<EncodedCellGeom> {
    if cell_tris.is_empty() {
        return Err(TalosError::MeshCodec("cannot encode empty cell".into()));
    }

    // Collect all referenced (key, raw_bits) pairs and deduplicate by exact key (bit-identical welding).
    let mut verts_with_keys: Vec<(u128, [u32; 3])> = Vec::with_capacity(cell_tris.len() * 3);
    for t in cell_tris {
        verts_with_keys.push((t.keys[0], t.verts[0]));
        verts_with_keys.push((t.keys[1], t.verts[1]));
        verts_with_keys.push((t.keys[2], t.verts[2]));
    }
    verts_with_keys.sort_unstable_by_key(|&(k, _)| k);
    verts_with_keys.dedup_by_key(|v| v.0);

    let v_count = verts_with_keys.len();
    let t_count = cell_tris.len();

    // Compute finite-only bbox (MESH_CODEC_PLAN.md §3.2)
    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    let mut any_finite = [false; 3];

    let mut dx = Vec::with_capacity(v_count);
    let mut dy = Vec::with_capacity(v_count);
    let mut dz = Vec::with_capacity(v_count);

    let mut prev_ox = 0u32;
    let mut prev_oy = 0u32;
    let mut prev_oz = 0u32;

    for &(_, raw) in &verts_with_keys {
        for axis in 0..3 {
            let fv = f32::from_bits(raw[axis]);
            if fv.is_finite() {
                any_finite[axis] = true;
                if fv < bmin[axis] {
                    bmin[axis] = fv;
                }
                if fv > bmax[axis] {
                    bmax[axis] = fv;
                }
            }
        }
        let ox = ord_bits(raw[0]);
        let oy = ord_bits(raw[1]);
        let oz = ord_bits(raw[2]);

        dx.push(zigzag_encode_i32(ox.wrapping_sub(prev_ox) as i32));
        dy.push(zigzag_encode_i32(oy.wrapping_sub(prev_oy) as i32));
        dz.push(zigzag_encode_i32(oz.wrapping_sub(prev_oz) as i32));

        prev_ox = ox;
        prev_oy = oy;
        prev_oz = oz;
    }

    for axis in 0..3 {
        if any_finite[axis] {
            bmin[axis] = canon_f32(bmin[axis]);
            bmax[axis] = canon_f32(bmax[axis]);
        } else {
            bmin[axis] = 0.0;
            bmax[axis] = 0.0;
        }
    }

    // Lookup vertex table indices via binary search on sorted Morton keys.
    let mut bytes = Vec::with_capacity(16 + v_count * 12 + t_count * 6);
    bytes.extend_from_slice(GEOM_MAGIC);
    bytes.push(GEOM_VERSION);
    bytes.extend_from_slice(&[0u8; 3]);
    encode_varint(v_count as u64, &mut bytes);
    encode_varint(t_count as u64, &mut bytes);

    byte_shuffle_u32(&dx, &mut bytes);
    byte_shuffle_u32(&dy, &mut bytes);
    byte_shuffle_u32(&dz, &mut bytes);

    let mut i0_vals = Vec::with_capacity(t_count);
    let mut i1_vals = Vec::with_capacity(t_count);
    let mut i2_vals = Vec::with_capacity(t_count);

    for t in cell_tris {
        let i0 = verts_with_keys
            .binary_search_by_key(&t.keys[0], |&(k, _)| k)
            .expect("vertex a must exist in cell vertex table") as i64;
        let i1 = verts_with_keys
            .binary_search_by_key(&t.keys[1], |&(k, _)| k)
            .expect("vertex b must exist in cell vertex table") as i64;
        let i2 = verts_with_keys
            .binary_search_by_key(&t.keys[2], |&(k, _)| k)
            .expect("vertex c must exist in cell vertex table") as i64;
        i0_vals.push(i0);
        i1_vals.push(i1);
        i2_vals.push(i2);
    }

    // I0: delta from previous i0 (non-negative by construction)
    let mut prev_i0: i64 = 0;
    for &i0 in &i0_vals {
        debug_assert!(i0 >= prev_i0, "i0 must be non-decreasing");
        encode_varint((i0 - prev_i0) as u64, &mut bytes);
        prev_i0 = i0;
    }
    // I1: zigzag(i1[t] - i0[t])
    for t in 0..t_count {
        encode_varint(zigzag_encode_i64(i1_vals[t] - i0_vals[t]), &mut bytes);
    }
    // I2: zigzag(i2[t] - i0[t])
    for t in 0..t_count {
        encode_varint(zigzag_encode_i64(i2_vals[t] - i0_vals[t]), &mut bytes);
    }

    Ok(EncodedCellGeom {
        bytes,
        tri_count: t_count as u32,
        vert_count: v_count as u32,
        bbox_min: bmin,
        bbox_max: bmax,
    })
}

/// Hardened `"TMCG"` GEOM blob decoder (MESH_CODEC_PLAN.md §9.3).
///
/// Treats input bytes as untrusted: validates header, bounds before allocating,
/// minimal varints, strictly ascending vertex table by `K`, non-decreasing `i0`,
/// canonical rotation, canonical triangle sort order, and zero trailing garbage.
pub fn decode_cell_geom(buf: &[u8]) -> Result<DecodedCellGeom> {
    if buf.len() < 8 {
        return Err(TalosError::MeshCodec(
            "GEOM blob shorter than 8-byte header".into(),
        ));
    }
    if &buf[0..4] != GEOM_MAGIC {
        return Err(TalosError::MeshCodec("invalid GEOM magic".into()));
    }
    if buf[4] != GEOM_VERSION {
        return Err(TalosError::MeshCodec(format!(
            "unsupported GEOM version {}",
            buf[4]
        )));
    }
    if buf[5..8] != [0, 0, 0] {
        return Err(TalosError::MeshCodec(
            "GEOM reserved header bytes must be zero".into(),
        ));
    }

    let mut pos = 8usize;
    let v_u64 = decode_varint(buf, &mut pos)?;
    let t_u64 = decode_varint(buf, &mut pos)?;

    if t_u64 == 0 {
        return Err(TalosError::MeshCodec("GEOM blob has zero triangles".into()));
    }

    let v_count = usize::try_from(v_u64)
        .map_err(|_| TalosError::MeshCodec("GEOM vert_count overflows usize".into()))?;
    let t_count = usize::try_from(t_u64)
        .map_err(|_| TalosError::MeshCodec("GEOM tri_count overflows usize".into()))?;

    // Check remaining bytes BEFORE allocating anything:
    // need 12 * v_count bytes for X/Y/Z planes plus at least 3 * t_count bytes for I0/I1/I2 varints.
    let plane_bytes = v_count
        .checked_mul(12)
        .ok_or_else(|| TalosError::MeshCodec("GEOM plane size overflow".into()))?;
    let min_idx_bytes = t_count
        .checked_mul(3)
        .ok_or_else(|| TalosError::MeshCodec("GEOM index size overflow".into()))?;
    let min_remaining = plane_bytes
        .checked_add(min_idx_bytes)
        .ok_or_else(|| TalosError::MeshCodec("GEOM total size overflow".into()))?;
    if buf.len().saturating_sub(pos) < min_remaining {
        return Err(TalosError::MeshCodec(
            "GEOM blob truncated before vertex/index payload".into(),
        ));
    }

    let axis_bytes = v_count * 4;
    let dx = byte_unshuffle_u32(&buf[pos..pos + axis_bytes], v_count)?;
    pos += axis_bytes;
    let dy = byte_unshuffle_u32(&buf[pos..pos + axis_bytes], v_count)?;
    pos += axis_bytes;
    let dz = byte_unshuffle_u32(&buf[pos..pos + axis_bytes], v_count)?;
    pos += axis_bytes;

    let mut vertices = Vec::with_capacity(v_count);
    let mut keys = Vec::with_capacity(v_count);
    let mut ox = 0u32;
    let mut oy = 0u32;
    let mut oz = 0u32;

    for i in 0..v_count {
        ox = ox.wrapping_add(zigzag_decode_i32(dx[i]) as u32);
        oy = oy.wrapping_add(zigzag_decode_i32(dy[i]) as u32);
        oz = oz.wrapping_add(zigzag_decode_i32(dz[i]) as u32);
        let raw = [unord_bits(ox), unord_bits(oy), unord_bits(oz)];
        let k = vertex_key_from_bits(raw);
        if i > 0 && k <= keys[i - 1] {
            return Err(TalosError::MeshCodec(
                "GEOM vertex table is not strictly ascending by Morton key".into(),
            ));
        }
        vertices.push(raw);
        keys.push(k);
    }

    let mut i0s = Vec::with_capacity(t_count);
    let mut prev_i0: u64 = 0;
    for _ in 0..t_count {
        let delta = decode_varint(buf, &mut pos)?;
        let cur = prev_i0
            .checked_add(delta)
            .ok_or_else(|| TalosError::MeshCodec("GEOM i0 overflow".into()))?;
        if cur >= v_u64 {
            return Err(TalosError::MeshCodec("GEOM i0 out of bounds".into()));
        }
        i0s.push(cur as u32);
        prev_i0 = cur;
    }

    let mut i1s = Vec::with_capacity(t_count);
    for &i0 in &i0s {
        let delta = zigzag_decode_i64(decode_varint(buf, &mut pos)?);
        let cur = (i0 as i64)
            .checked_add(delta)
            .ok_or_else(|| TalosError::MeshCodec("GEOM i1 overflow".into()))?;
        if cur < 0 || (cur as u64) >= v_u64 {
            return Err(TalosError::MeshCodec("GEOM i1 out of bounds".into()));
        }
        i1s.push(cur as u32);
    }

    let mut i2s = Vec::with_capacity(t_count);
    for &i0 in &i0s {
        let delta = zigzag_decode_i64(decode_varint(buf, &mut pos)?);
        let cur = (i0 as i64)
            .checked_add(delta)
            .ok_or_else(|| TalosError::MeshCodec("GEOM i2 overflow".into()))?;
        if cur < 0 || (cur as u64) >= v_u64 {
            return Err(TalosError::MeshCodec("GEOM i2 out of bounds".into()));
        }
        i2s.push(cur as u32);
    }

    if pos != buf.len() {
        return Err(TalosError::MeshCodec(format!(
            "GEOM blob has {} trailing bytes",
            buf.len() - pos
        )));
    }

    // Validate canonical rotation, canonical ordering, and verify every vertex in the table is used (uniqueness!).
    let mut used = vec![false; v_count];
    let mut triangles = Vec::with_capacity(t_count);
    let mut prev_tri_keys: Option<[u128; 3]> = None;

    for t in 0..t_count {
        let (a, b, c) = (i0s[t] as usize, i1s[t] as usize, i2s[t] as usize);
        used[a] = true;
        used[b] = true;
        used[c] = true;

        let tri_keys = [keys[a], keys[b], keys[c]];
        if !is_canonical_rotation(tri_keys) {
            return Err(TalosError::MeshCodec(
                "GEOM triangle is not in canonical rotation".into(),
            ));
        }
        if let Some(prev) = prev_tri_keys {
            if tri_keys < prev {
                return Err(TalosError::MeshCodec(
                    "GEOM triangles are not in canonical order".into(),
                ));
            }
        }
        prev_tri_keys = Some(tri_keys);
        triangles.push([i0s[t], i1s[t], i2s[t]]);
    }

    if used.iter().any(|&u| !u) {
        return Err(TalosError::MeshCodec(
            "GEOM vertex table contains unreferenced vertex".into(),
        ));
    }

    Ok(DecodedCellGeom {
        vertices,
        triangles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::canon::canonicalize_triangle;

    #[test]
    fn cell_geom_roundtrip_and_uniqueness() {
        let raw_tris = [
            [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[1.0f32, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            [[-0.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ];
        let mut tris: Vec<CanonicalTriangle> = raw_tris
            .iter()
            .enumerate()
            .map(|(i, t)| {
                canonicalize_triangle(
                    [
                        [t[0][0].to_bits(), t[0][1].to_bits(), t[0][2].to_bits()],
                        [t[1][0].to_bits(), t[1][1].to_bits(), t[1][2].to_bits()],
                        [t[2][0].to_bits(), t[2][1].to_bits(), t[2][2].to_bits()],
                    ],
                    i as u32,
                )
            })
            .collect();
        tris.sort_by(|a, b| {
            a.keys
                .cmp(&b.keys)
                .then_with(|| a.file_idx.cmp(&b.file_idx))
        });

        let enc = encode_cell_geom(&tris).unwrap();
        let dec = decode_cell_geom(&enc.bytes).unwrap();
        assert_eq!(dec.triangles.len(), tris.len());
        for (idx, t) in tris.iter().enumerate() {
            let [i0, i1, i2] = dec.triangles[idx];
            assert_eq!(dec.vertices[i0 as usize], t.verts[0]);
            assert_eq!(dec.vertices[i1 as usize], t.verts[1]);
            assert_eq!(dec.vertices[i2 as usize], t.verts[2]);
        }

        // Trailing garbage must be rejected
        let mut corrupted = enc.bytes.clone();
        corrupted.push(0x00);
        assert!(decode_cell_geom(&corrupted).is_err());
    }
}
