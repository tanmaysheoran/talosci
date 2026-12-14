//! Order-preserving IEEE-754 float keys and 96-bit Morton vertex keys (MESH_CODEC_PLAN.md §5.1–§5.2).

/// 8-bit -> 24-bit Morton spread lookup table (bit i -> bit 3*i).
const SPREAD8: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut out = 0u32;
        let mut bit = 0usize;
        while bit < 8 {
            if (i & (1 << bit)) != 0 {
                out |= 1u32 << (3 * bit);
            }
            bit += 1;
        }
        table[i] = out;
        i += 1;
    }
    table
};

/// Bijection `u32 -> u32` preserving total float order:
/// `-NaN < -inf < ... < -0.0 < +0.0 < ... < +inf < +NaN`.
#[inline]
pub const fn ord_bits(b: u32) -> u32 {
    if (b & 0x8000_0000) != 0 {
        !b
    } else {
        b | 0x8000_0000
    }
}

/// Exact inverse of `ord_bits`.
#[inline]
pub const fn unord_bits(k: u32) -> u32 {
    if (k & 0x8000_0000) != 0 {
        k & 0x7FFF_FFFF
    } else {
        !k
    }
}

#[inline]
pub fn ord(f: f32) -> u32 {
    ord_bits(f.to_bits())
}

#[inline]
pub fn unord(k: u32) -> f32 {
    f32::from_bits(unord_bits(k))
}

#[inline]
const fn spread32(x: u32) -> u128 {
    let b0 = SPREAD8[(x & 0xFF) as usize] as u128;
    let b1 = (SPREAD8[((x >> 8) & 0xFF) as usize] as u128) << 24;
    let b2 = (SPREAD8[((x >> 16) & 0xFF) as usize] as u128) << 48;
    let b3 = (SPREAD8[((x >> 24) & 0xFF) as usize] as u128) << 72;
    b0 | b1 | b2 | b3
}

/// 96-bit Morton interleave of `ord(x), ord(y), ord(z)`, MSB first,
/// with `x` as the most significant bit of each triple.
#[inline]
pub const fn vertex_key_from_bits(v: [u32; 3]) -> u128 {
    let ox = ord_bits(v[0]);
    let oy = ord_bits(v[1]);
    let oz = ord_bits(v[2]);
    (spread32(ox) << 2) | (spread32(oy) << 1) | spread32(oz)
}

#[inline]
pub fn vertex_key(v: [f32; 3]) -> u128 {
    vertex_key_from_bits([v[0].to_bits(), v[1].to_bits(), v[2].to_bits()])
}

/// Inverse of `vertex_key_from_bits`, returning raw `[x_bits, y_bits, z_bits]`.
pub const fn deinterleave_vertex_key(k: u128) -> [u32; 3] {
    let mut ox = 0u32;
    let mut oy = 0u32;
    let mut oz = 0u32;
    let mut i = 0u32;
    while i < 32 {
        let base = 3 * i;
        ox |= (((k >> (base + 2)) & 1) as u32) << i;
        oy |= (((k >> (base + 1)) & 1) as u32) << i;
        oz |= (((k >> base) & 1) as u32) << i;
        i += 1;
    }
    [unord_bits(ox), unord_bits(oy), unord_bits(oz)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ord_is_bijection_and_preserves_order() {
        let samples: [u32; 14] = [
            0xFFFF_FFFF, // -NaN max payload
            0xFF80_0001, // -NaN min payload
            f32::NEG_INFINITY.to_bits(),
            (-1e30f32).to_bits(),
            (-1.0f32).to_bits(),
            (-f32::MIN_POSITIVE).to_bits(),
            0x8000_0001, // -subnormal
            (-0.0f32).to_bits(),
            (0.0f32).to_bits(),
            0x0000_0001, // +subnormal
            f32::MIN_POSITIVE.to_bits(),
            1.0f32.to_bits(),
            f32::INFINITY.to_bits(),
            0x7FFF_FFFF, // +NaN
        ];
        for (idx, &b) in samples.iter().enumerate() {
            let k = ord_bits(b);
            assert_eq!(unord_bits(k), b);
            if idx > 0 {
                assert!(ord_bits(samples[idx - 1]) < k, "order broken at idx {idx}");
            }
        }
    }

    #[test]
    fn morton_roundtrip_and_msb_precedence() {
        let cases = [
            [0x0000_0000, 0x0000_0000, 0x0000_0000],
            [0x8000_0000, 0x0000_0000, 0x3F80_0000],
            [0xBF80_0000, 0x7FC0_1234, 0xFF80_0000],
            [0x43E1_0000, 0xC43B_8000, 0x435C_0000],
        ];
        for v in cases {
            let k = vertex_key_from_bits(v);
            // Must fit in 96 bits
            assert_eq!(k >> 96, 0);
            assert_eq!(deinterleave_vertex_key(k), v);
        }

        // Verify x is MSB of each triple: (ox=1, oy=0, oz=0) > (ox=0, oy=1, oz=1)
        let kx = vertex_key_from_bits([unord_bits(1), unord_bits(0), unord_bits(0)]);
        let kyz = vertex_key_from_bits([unord_bits(0), unord_bits(1), unord_bits(1)]);
        assert_eq!(kx, 0b100);
        assert_eq!(kyz, 0b011);
        assert!(kx > kyz);
    }
}
