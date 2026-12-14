//! HEAD blob (`"TMCH"`) encoder and hardened decoder (MESH_CODEC_PLAN.md §7.4 & §9.3).

use crate::error::{Result, TalosError};
use crate::mesh::bits::{decode_varint, encode_varint};
use crate::mesh::stl::STL_HEADER_LEN;

pub const HEAD_MAGIC: &[u8; 4] = b"TMCH";
pub const HEAD_VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadBlob {
    pub header: [u8; STL_HEADER_LEN],
    pub declared_count: u32,
    pub trailer: Vec<u8>,
}

pub fn encode_head_blob(head: &HeadBlob) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + STL_HEADER_LEN + 4 + 8 + head.trailer.len());
    out.extend_from_slice(HEAD_MAGIC);
    out.push(HEAD_VERSION);
    out.extend_from_slice(&[0u8; 3]);
    out.extend_from_slice(&head.header);
    out.extend_from_slice(&head.declared_count.to_le_bytes());
    encode_varint(head.trailer.len() as u64, &mut out);
    out.extend_from_slice(&head.trailer);
    out
}

pub fn decode_head_blob(buf: &[u8]) -> Result<HeadBlob> {
    // 8-byte prefix + 80-byte STL header + 4-byte count + >=1-byte trailer_len varint
    if buf.len() < 8 + STL_HEADER_LEN + 4 + 1 {
        return Err(TalosError::MeshCodec("HEAD blob too short".into()));
    }
    if &buf[0..4] != HEAD_MAGIC {
        return Err(TalosError::MeshCodec("invalid HEAD magic".into()));
    }
    if buf[4] != HEAD_VERSION {
        return Err(TalosError::MeshCodec(format!(
            "unsupported HEAD version {}",
            buf[4]
        )));
    }
    if buf[5..8] != [0, 0, 0] {
        return Err(TalosError::MeshCodec(
            "HEAD reserved bytes must be zero".into(),
        ));
    }

    let mut header = [0u8; STL_HEADER_LEN];
    header.copy_from_slice(&buf[8..8 + STL_HEADER_LEN]);
    let count_off = 8 + STL_HEADER_LEN;
    let declared_count = u32::from_le_bytes([
        buf[count_off],
        buf[count_off + 1],
        buf[count_off + 2],
        buf[count_off + 3],
    ]);

    let mut pos = count_off + 4;
    let trailer_len_u64 = decode_varint(buf, &mut pos)?;
    let trailer_len = usize::try_from(trailer_len_u64)
        .map_err(|_| TalosError::MeshCodec("HEAD trailer_len overflows usize".into()))?;
    if buf.len().saturating_sub(pos) != trailer_len {
        return Err(TalosError::MeshCodec(format!(
            "HEAD trailer length mismatch: declared {trailer_len}, have {}",
            buf.len().saturating_sub(pos)
        )));
    }

    Ok(HeadBlob {
        header,
        declared_count,
        trailer: buf[pos..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_blob_roundtrip_and_trailing_check() {
        let head = HeadBlob {
            header: [b'W'; STL_HEADER_LEN],
            declared_count: 12345,
            trailer: b"trailing-meta".to_vec(),
        };
        let enc = encode_head_blob(&head);
        assert_eq!(decode_head_blob(&enc).unwrap(), head);

        let mut bad = enc.clone();
        bad.push(0);
        assert!(decode_head_blob(&bad).is_err());
    }
}
