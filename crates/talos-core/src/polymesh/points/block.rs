use super::cuda::{Found, Gpu};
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

/// One block before compression: label deltas and both residual planes.
struct Planes {
    candidates: Vec<u32>,
    labels: Vec<u8>,
    xor: Vec<u8>,
    zigzag: Vec<u8>,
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

#[inline]
fn residuals(bits: u64, predicted: u64) -> (u64, u64) {
    (
        bits ^ predicted,
        zigzag(ordered(bits).wrapping_sub(ordered(predicted))),
    )
}

pub(super) fn encode(
    base: Points<'_>,
    target: Points<'_>,
    tree: &Tree<'_>,
    gpu: Option<&Gpu>,
    collect_pairs: bool,
) -> io::Result<Encoded> {
    debug_assert!(target.len() <= BLOCK);
    let planes = gpu
        .and_then(|gpu| {
            gpu.forward(target, |found| {
                device_planes(base, target, found, collect_pairs)
            })
        })
        .unwrap_or_else(|| cpu_planes(base, target, tree, collect_pairs));
    compress(planes)
}

/// The block's planes from the plugin's answer, or `None` unless every label is in
/// range and both residual planes are exactly those its labels give.
fn device_planes(
    base: Points<'_>,
    target: Points<'_>,
    found: Found,
    collect_pairs: bool,
) -> Option<Planes> {
    let len = target.len();
    if found.ids.len() != len
        || found.xor.len() != len * WIDTH
        || found.zigzag.len() != len * WIDTH
        || !found.in_range(base.len())
    {
        return None;
    }
    let Found {
        ids,
        ties,
        xor,
        zigzag,
    } = found;
    let mut labels = vec![0; len * 4];
    let mut previous = 0u32;
    for (i, &label) in ids.iter().enumerate() {
        let bits = target.bits(i);
        let predicted = prediction(base, label);
        for axis in 0..3 {
            let offset = len * axis * 8;
            let (expected_xor, expected_zigzag) = residuals(bits[axis], predicted[axis]);
            if u64::from_le_bytes(get_lane(&xor[offset..], len, i)) != expected_xor
                || u64::from_le_bytes(get_lane(&zigzag[offset..], len, i)) != expected_zigzag
            {
                return None;
            }
        }
        set_lane(
            &mut labels,
            len,
            i,
            label.wrapping_sub(previous).to_le_bytes(),
        );
        previous = label;
    }
    let candidates = if collect_pairs {
        ids.iter()
            .zip(&ties)
            .map(|(&label, &tied)| if tied != 0 { NONE } else { label })
            .collect()
    } else {
        Vec::new()
    };
    Some(Planes {
        candidates,
        labels,
        xor,
        zigzag,
    })
}

fn cpu_planes(
    base: Points<'_>,
    target: Points<'_>,
    tree: &Tree<'_>,
    collect_pairs: bool,
) -> Planes {
    let len = target.len();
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
            let (xor_bits, zigzag_bits) = residuals(bits[axis], predicted[axis]);
            set_lane(&mut xor[offset..], len, i, xor_bits.to_le_bytes());
            set_lane(
                &mut zigzag_residual[offset..],
                len,
                i,
                zigzag_bits.to_le_bytes(),
            );
        }
        if collect_pairs {
            candidates.push(if hit.tied { NONE } else { hit.label });
        }
    }
    Planes {
        candidates,
        labels,
        xor,
        zigzag: zigzag_residual,
    }
}

fn compress(planes: Planes) -> io::Result<Encoded> {
    let Planes {
        candidates,
        labels,
        xor,
        zigzag,
    } = planes;
    let mut compressor = zstd::bulk::Compressor::new(3)?;
    let labels = compressor.compress(&labels)?;
    let xor = compressor.compress(&xor)?;
    let zigzag = compressor.compress(&zigzag)?;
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

/// The absolute predictor labels of a block, each checked against the base.
fn predictors(base: Points<'_>, labels: &[u8]) -> io::Result<Vec<u32>> {
    let len = labels.len() / 4;
    let mut label = 0u32;
    (0..len)
        .map(|i| {
            label = label.wrapping_add(u32::from_le_bytes(get_lane(labels, len, i)));
            if label != NONE && label as usize >= base.len() {
                return Err(invalid("points predictor label outside the base"));
            }
            Ok(label)
        })
        .collect()
}

pub(super) fn decode(
    base: Points<'_>,
    gpu: Option<&Gpu>,
    labels: &[u8],
    mode: u8,
    residual: &[u8],
) -> io::Result<Vec<u8>> {
    if mode != XOR && mode != ORDERED_ZIGZAG {
        return Err(invalid("unknown points residual mode"));
    }
    if let Some(gpu) = gpu {
        let ids = predictors(base, labels)?;
        if let Some(xyz) = gpu.decode(&ids, residual, mode) {
            return Ok(xyz);
        }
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

    fn coordinates(points: &[[f64; 3]]) -> Vec<u8> {
        points
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    #[test]
    fn device_planes_are_used_only_when_they_match_the_cpu() {
        let base_bytes = coordinates(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [8.0, 4.0, 1.0]]);
        let target_bytes = coordinates(&[
            [0.5, 0.0, 0.0],
            [-0.0, 0.0, -0.0],
            [8.0, 4.0, 1.5],
            [1e200, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ]);
        let (base, target) = (Points(&base_bytes), Points(&target_bytes));
        let tree = Tree::new(base, base.bounds().unwrap());
        let cpu = cpu_planes(base, target, &tree, true);
        // A tie, and an overflowing distance that leaves no predictor.
        assert_eq!(cpu.candidates, [NONE, 0, 2, NONE, 1]);
        let honest = || {
            let (ids, ties) = (0..target.len() as u32)
                .map(|i| {
                    let hit = tree.nearest(target.at(i));
                    (hit.label, u8::from(hit.tied))
                })
                .unzip();
            Found {
                ids,
                ties,
                xor: cpu.xor.clone(),
                zigzag: cpu.zigzag.clone(),
            }
        };
        let gpu = device_planes(base, target, honest(), true).unwrap();
        assert_eq!(gpu.candidates, cpu.candidates);
        assert_eq!(gpu.labels, cpu.labels);
        assert_eq!(gpu.xor, cpu.xor);
        assert_eq!(gpu.zigzag, cpu.zigzag);
        assert!(device_planes(base, target, honest(), false)
            .unwrap()
            .candidates
            .is_empty());

        let damages: [fn(&mut Found); 7] = [
            |found| found.xor[7] ^= 1,
            |found| *found.zigzag.last_mut().unwrap() ^= 0x80,
            // In range, but not the predictor these residuals were made from.
            |found| found.ids[0] = 2,
            |found| found.ids[1] = 3,
            |found| found.ties[2] = 2,
            |found| found.ties[3] = 1,
            |found| {
                found.ties.pop();
            },
        ];
        for damage in damages {
            let mut found = honest();
            damage(&mut found);
            assert!(device_planes(base, target, found, true).is_none());
        }
    }

    #[test]
    fn predictors_are_absolute_and_checked_before_use() {
        let base_bytes = coordinates(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
        let base = Points(&base_bytes);
        let deltas = |ids: &[u32]| {
            let mut labels = vec![0; ids.len() * 4];
            let mut previous = 0u32;
            for (i, &id) in ids.iter().enumerate() {
                set_lane(
                    &mut labels,
                    ids.len(),
                    i,
                    id.wrapping_sub(previous).to_le_bytes(),
                );
                previous = id;
            }
            labels
        };
        let ids = [1, 0, NONE, 1];
        assert_eq!(predictors(base, &deltas(&ids)).unwrap(), ids);
        assert!(predictors(base, &deltas(&[0, 2])).is_err());
    }
}
