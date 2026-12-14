//! AUX section encoder and hardened decoder (MESH_CODEC_PLAN.md §7.2 & §9.3).
//!
//! Stores per-triangle rotation `r`, XOR normal residual words, and `u16` attributes
//! in canonical triangle order.

use crate::error::{Result, TalosError};
use crate::mesh::bits::{
    byte_shuffle_u16, byte_shuffle_u32, byte_unshuffle_u16, byte_unshuffle_u32, decode_varint,
    encode_varint,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellAuxData {
    pub rots: Vec<u8>,
    pub normal_residuals: Vec<[u32; 3]>,
    pub attrs: Vec<u16>,
}

impl CellAuxData {
    pub fn is_trivial(&self) -> bool {
        self.rots.iter().all(|&r| r == 0)
            && self.normal_residuals.iter().all(|&n| n == [0, 0, 0])
            && self.attrs.iter().all(|&a| a == 0)
    }
}

/// Encode a single cell's AUX section (including leading `section_len` varint).
pub fn encode_aux_section(data: &CellAuxData) -> Result<Vec<u8>> {
    let t = data.rots.len();
    if data.normal_residuals.len() != t || data.attrs.len() != t {
        return Err(TalosError::MeshCodec(
            "AUX input array lengths mismatch".into(),
        ));
    }

    let rot_bytes_len = t.div_ceil(4);
    let mut body = Vec::with_capacity(8 + rot_bytes_len + 14 * t);
    encode_varint(t as u64, &mut body);

    // Pack 2 bits per triangle, low bits first.
    let rot_start = body.len();
    body.resize(rot_start + rot_bytes_len, 0);
    for (idx, &r) in data.rots.iter().enumerate() {
        if r > 2 {
            return Err(TalosError::MeshCodec(format!("invalid rotation value {r}")));
        }
        body[rot_start + (idx / 4)] |= (r & 0x03) << (2 * (idx % 4));
    }

    // Flatten 3*T residual words (nx, ny, nz per triangle) and byte-shuffle (w=4).
    let mut nrm_flat = Vec::with_capacity(3 * t);
    for &n in &data.normal_residuals {
        nrm_flat.push(n[0]);
        nrm_flat.push(n[1]);
        nrm_flat.push(n[2]);
    }
    byte_shuffle_u32(&nrm_flat, &mut body);

    // Byte-shuffle T u16 attributes (w=2).
    byte_shuffle_u16(&data.attrs, &mut body);

    let mut out = Vec::with_capacity(8 + body.len());
    encode_varint(body.len() as u64, &mut out);
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decode a single AUX section body (slice AFTER `section_len`, exact length = `section_len`).
pub fn decode_aux_section_body(body: &[u8], expected_tris: u32) -> Result<CellAuxData> {
    let mut pos = 0usize;
    let t_u64 = decode_varint(body, &mut pos)?;
    if t_u64 != expected_tris as u64 {
        return Err(TalosError::MeshCodec(format!(
            "AUX tri_count mismatch: expected {expected_tris}, got {t_u64}"
        )));
    }
    let t = t_u64 as usize;
    let rot_len = t.div_ceil(4);
    let nrm_len = t
        .checked_mul(12)
        .ok_or_else(|| TalosError::MeshCodec("AUX nrm size overflow".into()))?;
    let attr_len = t
        .checked_mul(2)
        .ok_or_else(|| TalosError::MeshCodec("AUX attr size overflow".into()))?;
    let expected_payload = rot_len
        .checked_add(nrm_len)
        .and_then(|v| v.checked_add(attr_len))
        .ok_or_else(|| TalosError::MeshCodec("AUX total size overflow".into()))?;

    if body.len().saturating_sub(pos) != expected_payload {
        return Err(TalosError::MeshCodec(format!(
            "AUX section length mismatch: expected {} remaining bytes, have {}",
            expected_payload,
            body.len().saturating_sub(pos)
        )));
    }

    let rot_slice = &body[pos..pos + rot_len];
    pos += rot_len;
    let mut rots = Vec::with_capacity(t);
    for idx in 0..t {
        let r = (rot_slice[idx / 4] >> (2 * (idx % 4))) & 0x03;
        if r > 2 {
            return Err(TalosError::MeshCodec(format!(
                "invalid rotation value {r} in AUX section"
            )));
        }
        rots.push(r);
    }
    // Verify unused high padding bits in the final ROT byte are zero.
    let rem = t % 4;
    if rem != 0 {
        let used_mask = (1u8 << (2 * rem)) - 1;
        if (rot_slice[rot_len - 1] & !used_mask) != 0 {
            return Err(TalosError::MeshCodec(
                "non-zero padding bits in AUX ROT byte".into(),
            ));
        }
    }

    let nrm_flat = byte_unshuffle_u32(&body[pos..pos + nrm_len], 3 * t)?;
    pos += nrm_len;
    let mut normal_residuals = Vec::with_capacity(t);
    for chunk in nrm_flat.chunks_exact(3) {
        normal_residuals.push([chunk[0], chunk[1], chunk[2]]);
    }

    let attrs = byte_unshuffle_u16(&body[pos..pos + attr_len], t)?;

    Ok(CellAuxData {
        rots,
        normal_residuals,
        attrs,
    })
}

/// Scan a concatenated stream of length-prefixed sections and return `(body_start, body_end)`
/// byte ranges for each cell.
pub fn scan_section_ranges(stream: &[u8], expected_sections: usize) -> Result<Vec<(usize, usize)>> {
    let mut ranges = Vec::with_capacity(expected_sections);
    let mut pos = 0usize;
    for _ in 0..expected_sections {
        let sec_len = decode_varint(stream, &mut pos)?;
        let sec_len_usize = usize::try_from(sec_len)
            .map_err(|_| TalosError::MeshCodec("section length overflows usize".into()))?;
        let end = pos
            .checked_add(sec_len_usize)
            .ok_or_else(|| TalosError::MeshCodec("section end overflow".into()))?;
        if end > stream.len() {
            return Err(TalosError::MeshCodec("truncated section stream".into()));
        }
        ranges.push((pos, end));
        pos = end;
    }
    if pos != stream.len() {
        return Err(TalosError::MeshCodec(format!(
            "section stream has {} trailing bytes",
            stream.len() - pos
        )));
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aux_section_roundtrip_and_padding_check() {
        let data = CellAuxData {
            rots: vec![0, 1, 2, 1, 0],
            normal_residuals: vec![[0, 0, 0], [1, 2, 3], [0xFF, 0, 1], [0, 0, 0], [42, 43, 44]],
            attrs: vec![0, 1, 0x1234, 0xFFFF, 7],
        };
        let encoded = encode_aux_section(&data).unwrap();
        let ranges = scan_section_ranges(&encoded, 1).unwrap();
        let (s, e) = ranges[0];
        let decoded = decode_aux_section_body(&encoded[s..e], 5).unwrap();
        assert_eq!(decoded, data);
    }
}
