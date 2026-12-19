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
#[cfg_attr(test, derive(Debug, PartialEq))]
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

impl Planes {
    /// The planes of `target`, in row order, from each row's predictor label and tie
    /// flag as `nearest` gives them for its index and bits. Every label must be `NONE`
    /// or below `base.len()`.
    fn pack(
        base: Points<'_>,
        target: Points<'_>,
        collect_pairs: bool,
        downloaded: Option<(Vec<u8>, Vec<u8>)>,
        mut nearest: impl FnMut(usize, [u64; 3]) -> (u32, bool),
    ) -> Option<Self> {
        let len = target.len();
        // In full-transfer mode validate the supplied buffers in place. Do
        // not also allocate 12 MiB of duplicate planes per full-sized block.
        let verify = downloaded.is_some();
        let (xor, zigzag) =
            downloaded.unwrap_or_else(|| (vec![0; len * WIDTH], vec![0; len * WIDTH]));
        let mut planes = Self {
            candidates: Vec::with_capacity(if collect_pairs { len } else { 0 }),
            labels: vec![0; len * 4],
            xor,
            zigzag,
        };
        let mut previous = 0u32;
        for i in 0..len {
            let bits = target.bits(i);
            let (label, tied) = nearest(i, bits);
            set_lane(
                &mut planes.labels,
                len,
                i,
                label.wrapping_sub(previous).to_le_bytes(),
            );
            previous = label;
            let predicted = prediction(base, label);
            for axis in 0..3 {
                let offset = len * axis * 8;
                let (xor, zigzag) = residuals(bits[axis], predicted[axis]);
                if verify {
                    if get_lane::<8>(&planes.xor[offset..], len, i) != xor.to_le_bytes()
                        || get_lane::<8>(&planes.zigzag[offset..], len, i) != zigzag.to_le_bytes()
                    {
                        return None;
                    }
                } else {
                    set_lane(&mut planes.xor[offset..], len, i, xor.to_le_bytes());
                    set_lane(&mut planes.zigzag[offset..], len, i, zigzag.to_le_bytes());
                }
            }
            if collect_pairs {
                planes.candidates.push(if tied { NONE } else { label });
            }
        }
        Some(planes)
    }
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
            gpu.forward(target, |found, with_planes| {
                device_planes(base, target, found, with_planes, collect_pairs)
            })
        })
        .unwrap_or_else(|| cpu_planes(base, target, tree, collect_pairs));
    compress(planes)
}

/// The block's planes from the plugin's labels and tie flags, or `None` unless there is
/// one in-range label and tie flag per target. The host writes both residual planes.
/// The plugin's own planes must be absent unless requested (`with_planes`), and then
/// equal the host's byte for byte, so empty planes never pass as checked ones.
fn device_planes(
    base: Points<'_>,
    target: Points<'_>,
    found: Found,
    with_planes: bool,
    collect_pairs: bool,
) -> Option<Planes> {
    let len = target.len();
    let plane_len = if with_planes { len * WIDTH } else { 0 };
    if found.ids.len() != len
        || found.xor.len() != plane_len
        || found.zigzag.len() != plane_len
        || !found.in_range(base.len())
    {
        return None;
    }
    let downloaded = with_planes.then_some((found.xor, found.zigzag));
    Planes::pack(base, target, collect_pairs, downloaded, |i, _| {
        (found.ids[i], found.ties[i] != 0)
    })
}

fn cpu_planes(
    base: Points<'_>,
    target: Points<'_>,
    tree: &Tree<'_>,
    collect_pairs: bool,
) -> Planes {
    Planes::pack(base, target, collect_pairs, None, |_, bits| {
        let hit = tree.nearest(bits.map(f64::from_bits));
        (hit.label, hit.tied)
    })
    .expect("CPU packing has no downloaded planes to reject")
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

    /// Base and target bytes with a tie, ±0, a negative ordered difference, an
    /// overflowing distance that leaves no predictor, and wrapping label deltas.
    fn sample() -> (Vec<u8>, Vec<u8>) {
        (
            coordinates(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [8.0, 4.0, 1.0]]),
            coordinates(&[
                [0.5, 0.0, 0.0],
                [-0.0, 0.0, -0.0],
                [8.0, 4.0, 1.5],
                [1e200, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [8.0, -4.0, 1.0],
            ]),
        )
    }

    /// The plugin's honest answer, with its residual planes only when given.
    fn answer(tree: &Tree<'_>, target: Points<'_>, planes: Option<&Planes>) -> Found {
        let (ids, ties) = (0..target.len() as u32)
            .map(|i| {
                let hit = tree.nearest(target.at(i));
                (hit.label, u8::from(hit.tied))
            })
            .unzip();
        let (xor, zigzag) = planes
            .map(|p| (p.xor.clone(), p.zigzag.clone()))
            .unwrap_or_default();
        Found {
            ids,
            ties,
            xor,
            zigzag,
        }
    }

    /// The planes by the plugin ABI's layout, apart from `Planes::pack`: byte `j` of
    /// axis `a` of row `i` at `(8 * a + j) * n + i`, and of label deltas at `j * n + i`.
    fn reference(base: Points<'_>, target: Points<'_>, tree: &Tree<'_>) -> Planes {
        // The key of `f64::total_cmp`, whose wrapping differences are those of `ordered`.
        let key = |bits: u64| {
            let v = bits as i64;
            v ^ (((v >> 63) as u64) >> 1) as i64
        };
        let n = target.len();
        let mut planes = Planes {
            candidates: Vec::new(),
            labels: vec![0; n * 4],
            xor: vec![0; n * WIDTH],
            zigzag: vec![0; n * WIDTH],
        };
        let mut previous = 0u32;
        for i in 0..n {
            let hit = tree.nearest(target.at(i as u32));
            planes
                .candidates
                .push(if hit.tied { NONE } else { hit.label });
            let delta = hit.label.wrapping_sub(previous);
            previous = hit.label;
            for j in 0..4 {
                planes.labels[j * n + i] = (delta >> (8 * j)) as u8;
            }
            let predicted = if hit.label == NONE {
                [0; 3]
            } else {
                base.bits(hit.label as usize)
            };
            for (a, (t, p)) in target.bits(i).into_iter().zip(predicted).enumerate() {
                let d = key(t).wrapping_sub(key(p));
                let z = ((d << 1) ^ (d >> 63)) as u64;
                for j in 0..8 {
                    planes.xor[(8 * a + j) * n + i] = ((t ^ p) >> (8 * j)) as u8;
                    planes.zigzag[(8 * a + j) * n + i] = (z >> (8 * j)) as u8;
                }
            }
        }
        planes
    }

    #[test]
    fn both_transfers_give_the_cpu_planes() {
        let (base_bytes, target_bytes) = sample();
        let (base, target) = (Points(&base_bytes), Points(&target_bytes));
        let tree = Tree::new(base, base.bounds().unwrap());
        let cpu = cpu_planes(base, target, &tree, true);
        assert_eq!(cpu.candidates, [NONE, 0, 2, NONE, 1, 2]);
        assert_eq!(cpu, reference(base, target, &tree));
        let unpaired = cpu_planes(base, target, &tree, false);
        assert_eq!(
            unpaired,
            Planes {
                candidates: Vec::new(),
                ..reference(base, target, &tree)
            }
        );

        for with_planes in [false, true] {
            let downloaded = || answer(&tree, target, with_planes.then_some(&cpu));
            assert_eq!(
                device_planes(base, target, downloaded(), with_planes, true).as_ref(),
                Some(&cpu)
            );
            assert_eq!(
                device_planes(base, target, downloaded(), with_planes, false).as_ref(),
                Some(&unpaired)
            );
        }
        for (mode, residual) in [(XOR, &cpu.xor), (ORDERED_ZIGZAG, &cpu.zigzag)] {
            assert_eq!(
                decode(base, None, &cpu.labels, mode, residual).unwrap(),
                target_bytes
            );
        }
    }

    #[test]
    fn malformed_answers_fall_back_to_the_cpu() {
        let (base_bytes, target_bytes) = sample();
        let (base, target) = (Points(&base_bytes), Points(&target_bytes));
        let tree = Tree::new(base, base.bounds().unwrap());
        let cpu = cpu_planes(base, target, &tree, true);
        let rejected = |found: Found, with_planes: bool| {
            device_planes(base, target, found, with_planes, true).is_none()
        };

        // Either transfer: labels and tie flags are checked before any is used.
        let bad_labels: [fn(&mut Found); 6] = [
            |found| found.ids[1] = 3,
            |found| found.ties[2] = 2,
            // Tied without a label.
            |found| found.ties[3] = 1,
            |found| {
                found.ties.pop();
            },
            |found| {
                found.ids.pop();
                found.ties.pop();
            },
            |found| {
                found.ids.push(0);
                found.ties.push(0);
            },
        ];
        for with_planes in [false, true] {
            for damage in bad_labels {
                let mut found = answer(&tree, target, with_planes.then_some(&cpu));
                damage(&mut found);
                assert!(rejected(found, with_planes));
            }
        }

        // Requested planes must be whole and exact: empty ones never pass as checked.
        let bad_planes: [fn(&mut Found); 6] = [
            |found| found.xor[7] ^= 1,
            |found| *found.zigzag.last_mut().unwrap() ^= 0x80,
            // In range, but not the predictor these planes were made from.
            |found| found.ids[0] = 2,
            |found| found.xor.clear(),
            |found| {
                found.xor.clear();
                found.zigzag.clear();
            },
            |found| {
                found.zigzag.pop();
            },
        ];
        for damage in bad_planes {
            let mut found = answer(&tree, target, Some(&cpu));
            damage(&mut found);
            assert!(rejected(found, true));
        }
        // Planes that were not requested are not trusted either.
        assert!(rejected(answer(&tree, target, Some(&cpu)), false));

        // Without planes, only the search contract makes a label the nearest. Any
        // in-range label still gives planes that restore the target exactly.
        let mut found = answer(&tree, target, None);
        found.ids[0] = 2;
        let planes = device_planes(base, target, found, false, true).unwrap();
        assert_ne!(planes.labels, cpu.labels);
        for (mode, residual) in [(XOR, &planes.xor), (ORDERED_ZIGZAG, &planes.zigzag)] {
            assert_eq!(
                decode(base, None, &planes.labels, mode, residual).unwrap(),
                target_bytes
            );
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
