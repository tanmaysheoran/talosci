//! Primitive binary helpers for `mesh-cells-v1`: minimal unsigned LEB128 varints,
//! zigzag encoding, and byte-shuffling (MESH_CODEC_PLAN.md §7).

use crate::error::{Result, TalosError};

/// Encode `val` in minimal unsigned LEB128.
#[inline]
pub fn encode_varint(mut val: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
            out.push(byte);
        } else {
            out.push(byte);
            break;
        }
    }
}

/// Decode minimal unsigned LEB128. Rejects EOF, overflow, and non-minimal encodings.
#[inline]
pub fn decode_varint(buf: &[u8], pos: &mut usize) -> Result<u64> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    loop {
        if *pos >= buf.len() {
            return Err(TalosError::MeshCodec(
                "unexpected EOF decoding varint".into(),
            ));
        }
        let byte = buf[*pos];
        *pos += 1;

        if shift == 63 && byte > 0x01 {
            return Err(TalosError::MeshCodec("varint u64 overflow".into()));
        }
        // Reject non-minimal encoding (trailing 0x00 byte after continuation bit).
        if shift > 0 && byte == 0 {
            return Err(TalosError::MeshCodec("non-minimal varint encoding".into()));
        }
        result |= ((byte & 0x7F) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift > 63 {
            return Err(TalosError::MeshCodec("varint exceeds 10 bytes".into()));
        }
    }
}

#[inline]
pub const fn zigzag_encode_i32(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

#[inline]
pub const fn zigzag_decode_i32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

#[inline]
pub const fn zigzag_encode_i64(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

#[inline]
pub const fn zigzag_decode_i64(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// Byte-shuffle `m` little-endian `u32` values into 4 planes of `m` bytes (plane 0 = LSB, plane 3 = MSB).
pub fn byte_shuffle_u32(vals: &[u32], out: &mut Vec<u8>) {
    let m = vals.len();
    let start = out.len();
    out.resize(start + m * 4, 0);
    let dst = &mut out[start..];
    let (p0, rest) = dst.split_at_mut(m);
    let (p1, rest) = rest.split_at_mut(m);
    let (p2, p3) = rest.split_at_mut(m);
    for (i, &v) in vals.iter().enumerate() {
        let b = v.to_le_bytes();
        p0[i] = b[0];
        p1[i] = b[1];
        p2[i] = b[2];
        p3[i] = b[3];
    }
}

/// Unshuffle 4 planes of `count` bytes into `count` `u32` values.
pub fn byte_unshuffle_u32(src: &[u8], count: usize) -> Result<Vec<u32>> {
    let needed = count
        .checked_mul(4)
        .ok_or_else(|| TalosError::MeshCodec("u32 unshuffle length overflow".into()))?;
    if src.len() < needed {
        return Err(TalosError::MeshCodec(format!(
            "truncated u32 byte-shuffled planes: need {needed}, have {}",
            src.len()
        )));
    }
    let p0 = &src[0..count];
    let p1 = &src[count..2 * count];
    let p2 = &src[2 * count..3 * count];
    let p3 = &src[3 * count..4 * count];
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push(u32::from_le_bytes([p0[i], p1[i], p2[i], p3[i]]));
    }
    Ok(out)
}

/// Byte-shuffle `m` little-endian `u16` values into 2 planes of `m` bytes (plane 0 = LSB, plane 1 = MSB).
pub fn byte_shuffle_u16(vals: &[u16], out: &mut Vec<u8>) {
    let m = vals.len();
    let start = out.len();
    out.resize(start + m * 2, 0);
    let dst = &mut out[start..];
    let (p0, p1) = dst.split_at_mut(m);
    for (i, &v) in vals.iter().enumerate() {
        let b = v.to_le_bytes();
        p0[i] = b[0];
        p1[i] = b[1];
    }
}

/// Unshuffle 2 planes of `count` bytes into `count` `u16` values.
pub fn byte_unshuffle_u16(src: &[u8], count: usize) -> Result<Vec<u16>> {
    let needed = count
        .checked_mul(2)
        .ok_or_else(|| TalosError::MeshCodec("u16 unshuffle length overflow".into()))?;
    if src.len() < needed {
        return Err(TalosError::MeshCodec(format!(
            "truncated u16 byte-shuffled planes: need {needed}, have {}",
            src.len()
        )));
    }
    let p0 = &src[0..count];
    let p1 = &src[count..2 * count];
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push(u16::from_le_bytes([p0[i], p1[i]]));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_roundtrip_and_rejects_non_minimal() {
        let values = [
            0u64,
            1,
            127,
            128,
            255,
            16383,
            16384,
            u32::MAX as u64,
            u64::MAX,
        ];
        for &v in &values {
            let mut buf = Vec::new();
            encode_varint(v, &mut buf);
            let mut pos = 0;
            assert_eq!(decode_varint(&buf, &mut pos).unwrap(), v);
            assert_eq!(pos, buf.len());
        }
        // Non-minimal zero: [0x80, 0x00]
        let mut pos = 0;
        assert!(decode_varint(&[0x80, 0x00], &mut pos).is_err());
        // Non-minimal 1: [0x81, 0x00]
        let mut pos = 0;
        assert!(decode_varint(&[0x81, 0x00], &mut pos).is_err());
        // Overflow 10th byte = 0x02
        let mut pos = 0;
        let overflow = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
        assert!(decode_varint(&overflow, &mut pos).is_err());
    }

    #[test]
    fn zigzag_roundtrip_extremes() {
        for v in [0i32, 1, -1, 2, -2, i32::MAX, i32::MIN] {
            assert_eq!(zigzag_decode_i32(zigzag_encode_i32(v)), v);
        }
        for v in [0i64, 1, -1, 2, -2, i64::MAX, i64::MIN] {
            assert_eq!(zigzag_decode_i64(zigzag_encode_i64(v)), v);
        }
    }

    #[test]
    fn byte_shuffle_roundtrip() {
        let vals32 = [0x1122_3344u32, 0xAABB_CCDD, 0x0000_0001];
        let mut buf = Vec::new();
        byte_shuffle_u32(&vals32, &mut buf);
        assert_eq!(buf[0..3], [0x44, 0xDD, 0x01]); // plane 0 = LSB
        assert_eq!(buf[9..12], [0x11, 0xAA, 0x00]); // plane 3 = MSB
        assert_eq!(byte_unshuffle_u32(&buf, vals32.len()).unwrap(), vals32);

        let vals16 = [0x1234u16, 0xABCD];
        let mut buf16 = Vec::new();
        byte_shuffle_u16(&vals16, &mut buf16);
        assert_eq!(buf16, [0x34, 0xCD, 0x12, 0xAB]);
        assert_eq!(byte_unshuffle_u16(&buf16, vals16.len()).unwrap(), vals16);
    }
}
