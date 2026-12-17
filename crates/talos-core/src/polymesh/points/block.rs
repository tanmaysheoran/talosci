use super::search::{Points, Tree, NONE, WIDTH};
use super::{invalid, BLOCK};
use std::io;

const SIGN: u64 = 1 << 63;
const XOR: u8 = 0;
const ORDERED_ZIGZAG: u8 = 1;

pub(super) struct Encoded {
    pub(super) candidates: Vec<u32>,
    pub(super) labels: Vec<u8>,
    pub(super) mode: u8,
    pub(super) residual: Vec<u8>,
}

#[inline]
fn ordered(bits: u64) -> u64 {
    if bits & SIGN != 0 {
        !bits
    } else {
        bits ^ SIGN
    }
}

#[inline]
fn from_ordered(bits: u64) -> u64 {
    if bits & SIGN != 0 {
        bits ^ SIGN
    } else {
        !bits
    }
}

#[inline]
fn zigzag(value: u64) -> u64 {
    (value << 1) ^ ((value as i64 >> 63) as u64)
}

#[inline]
fn unzigzag(value: u64) -> u64 {
    (value >> 1) ^ 0u64.wrapping_sub(value & 1)
}

#[inline]
fn set_lane<const N: usize>(planes: &mut [u8], len: usize, row: usize, bytes: [u8; N]) {
    for (i, byte) in bytes.into_iter().enumerate() {
        planes[i * len + row] = byte;
    }
}

#[inline]
fn get_lane<const N: usize>(planes: &[u8], len: usize, row: usize) -> [u8; N] {
    std::array::from_fn(|i| planes[i * len + row])
}

#[inline]
fn prediction(base: Points<'_>, label: u32) -> [u64; 3] {
    if label == NONE {
        [0; 3]
    } else {
        base.bits(label as usize)
    }
}

pub(super) fn encode(
    base: Points<'_>,
    target: Points<'_>,
    tree: &Tree<'_>,
    collect_pairs: bool,
) -> io::Result<Encoded> {
    let len = target.len();
    debug_assert!(len <= BLOCK);
    let mut candidates = Vec::with_capacity(if collect_pairs { len } else { 0 });
    let mut labels = vec![0; len * 4];
    let mut xor = vec![0; len * WIDTH];
    let mut zigzag_residual = vec![0; len * WIDTH];
    let mut previous = 0u32;
    for i in 0..len {
        let bits = target.bits(i);
        let hit = tree.nearest(bits.map(f64::from_bits));
        set_lane(
            &mut labels,
            len,
            i,
            hit.label.wrapping_sub(previous).to_le_bytes(),
        );
        previous = hit.label;
        let predicted = prediction(base, hit.label);
        for axis in 0..3 {
            let offset = len * axis * 8;
            set_lane(
                &mut xor[offset..],
                len,
                i,
                (bits[axis] ^ predicted[axis]).to_le_bytes(),
            );
            let delta = ordered(bits[axis]).wrapping_sub(ordered(predicted[axis]));
            set_lane(
                &mut zigzag_residual[offset..],
                len,
                i,
                zigzag(delta).to_le_bytes(),
            );
        }
        if collect_pairs {
            candidates.push(if hit.tied { NONE } else { hit.label });
        }
    }
    let mut compressor = zstd::bulk::Compressor::new(3)?;
    let labels = compressor.compress(&labels)?;
    let xor = compressor.compress(&xor)?;
    let zigzag = compressor.compress(&zigzag_residual)?;
    // Both modes have the same framing cost. Choose XOR on exact size ties.
    let (mode, residual) = if zigzag.len() < xor.len() {
        (ORDERED_ZIGZAG, zigzag)
    } else {
        (XOR, xor)
    };
    Ok(Encoded {
        candidates,
        labels,
        mode,
        residual,
    })
}

pub(super) fn decode(
    base: Points<'_>,
    labels: &[u8],
    mode: u8,
    residual: &[u8],
) -> io::Result<Vec<u8>> {
    if mode != XOR && mode != ORDERED_ZIGZAG {
        return Err(invalid("unknown points residual mode"));
    }
    let len = labels.len() / 4;
    let mut output = Vec::with_capacity(len * WIDTH);
    let mut label = 0u32;
    for i in 0..len {
        label = label.wrapping_add(u32::from_le_bytes(get_lane(labels, len, i)));
        if label != NONE && label as usize >= base.len() {
            return Err(invalid("points predictor label outside the base"));
        }
        for (axis, predicted) in prediction(base, label).into_iter().enumerate() {
            let encoded = u64::from_le_bytes(get_lane(&residual[len * axis * 8..], len, i));
            let bits = if mode == XOR {
                encoded ^ predicted
            } else {
                from_ordered(ordered(predicted).wrapping_add(unzigzag(encoded)))
            };
            output.extend_from_slice(&bits.to_le_bytes());
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_order_and_wrapping_residual() {
        let values = [-f64::MAX, -100.0, -0.0, 0.0, 1.0, f64::MAX];
        assert!(values
            .windows(2)
            .all(|p| ordered(p[0].to_bits()) < ordered(p[1].to_bits())));
        for base in values {
            for target in values {
                let residual = ordered(target.to_bits()).wrapping_sub(ordered(base.to_bits()));
                let result = ordered(base.to_bits()).wrapping_add(unzigzag(zigzag(residual)));
                assert_eq!(from_ordered(result), target.to_bits());
            }
        }
    }
}
