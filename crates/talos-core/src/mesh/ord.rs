//! ORD section encoder and hardened decoder (MESH_CODEC_PLAN.md §7.3 & §9.3).
//!
//! Encodes the permutation `dest[c] -> original_file_index` per cell.

use crate::error::{Result, TalosError};
use crate::mesh::bits::{decode_varint, encode_varint, zigzag_decode_i64, zigzag_encode_i64};

/// Encode a single cell's ORD section (including leading `section_len` varint).
pub fn encode_ord_section(dests: &[u32]) -> Result<Vec<u8>> {
    if dests.is_empty() {
        return Err(TalosError::MeshCodec(
            "cannot encode empty ORD section".into(),
        ));
    }
    let mut body = Vec::with_capacity(8 + dests.len() * 3);
    encode_varint(dests.len() as u64, &mut body);
    encode_varint(dests[0] as u64, &mut body);
    let mut prev = dests[0] as i64;
    for &d in &dests[1..] {
        let cur = d as i64;
        encode_varint(zigzag_encode_i64(cur - prev), &mut body);
        prev = cur;
    }

    let mut out = Vec::with_capacity(8 + body.len());
    encode_varint(body.len() as u64, &mut out);
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decode a single ORD section body (slice AFTER `section_len`), validating `dest < total_tris`.
pub fn decode_ord_section_body(
    body: &[u8],
    expected_tris: u32,
    total_tris: u32,
) -> Result<Vec<u32>> {
    let mut pos = 0usize;
    let t_u64 = decode_varint(body, &mut pos)?;
    if t_u64 != expected_tris as u64 {
        return Err(TalosError::MeshCodec(format!(
            "ORD tri_count mismatch: expected {expected_tris}, got {t_u64}"
        )));
    }
    let t = t_u64 as usize;
    if t == 0 {
        return Err(TalosError::MeshCodec(
            "ORD section has zero triangles".into(),
        ));
    }
    // Need at least 1 byte per entry
    if body.len().saturating_sub(pos) < t {
        return Err(TalosError::MeshCodec("ORD section truncated".into()));
    }

    let first = decode_varint(body, &mut pos)?;
    if first >= total_tris as u64 {
        return Err(TalosError::MeshCodec("ORD dest[0] out of bounds".into()));
    }
    let mut dests = Vec::with_capacity(t);
    dests.push(first as u32);
    let mut prev = first as i64;

    for _ in 1..t {
        let delta = zigzag_decode_i64(decode_varint(body, &mut pos)?);
        let cur = prev
            .checked_add(delta)
            .ok_or_else(|| TalosError::MeshCodec("ORD dest overflow".into()))?;
        if cur < 0 || (cur as u64) >= total_tris as u64 {
            return Err(TalosError::MeshCodec("ORD dest out of bounds".into()));
        }
        dests.push(cur as u32);
        prev = cur;
    }

    if pos != body.len() {
        return Err(TalosError::MeshCodec(format!(
            "ORD section has {} trailing bytes",
            body.len() - pos
        )));
    }

    Ok(dests)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::aux::scan_section_ranges;

    #[test]
    fn ord_section_roundtrip() {
        let dests = vec![10, 2, 100, 99, 0, 50];
        let enc = encode_ord_section(&dests).unwrap();
        let ranges = scan_section_ranges(&enc, 1).unwrap();
        let (s, e) = ranges[0];
        let dec = decode_ord_section_body(&enc[s..e], 6, 101).unwrap();
        assert_eq!(dec, dests);

        // Out-of-bounds total_tris must fail
        assert!(decode_ord_section_body(&enc[s..e], 6, 100).is_err());
    }
}
