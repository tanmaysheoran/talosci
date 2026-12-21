use super::*;

pub(super) fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for word in bytes.chunks_exact(4) {
        let label = u32::from_le_bytes(word.try_into().unwrap());
        hash = (hash ^ u64::from(label)).wrapping_mul(0x100_0000_01b3);
    }
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^ (hash >> 33)
}

pub(super) fn polygon(
    raw: &[u8],
    n_points: usize,
    map: Option<(&[u8], Option<&[u8]>)>,
    ring: &mut Vec<u32>,
    scratch: &mut Vec<u32>,
) -> Result<Option<u8>> {
    ring.clear();
    for bytes in raw.chunks_exact(4) {
        let label = u32::from_le_bytes(bytes.try_into().unwrap());
        if label as usize >= n_points {
            return Err(bad(format!(
                "invalid vertex label {label} (points={n_points})"
            )));
        }
        ring.push(label);
    }
    let duplicate = if ring.len() <= 16 {
        ring.iter()
            .enumerate()
            .any(|(i, vertex)| ring[..i].contains(vertex))
    } else {
        scratch.clear();
        scratch.extend_from_slice(ring);
        scratch.sort_unstable();
        scratch.windows(2).any(|pair| pair[0] == pair[1])
    };
    if duplicate {
        return Err(bad("repeated vertex label in polygon"));
    }
    let mut worst = 0;
    if let Some((map, classes)) = map {
        for label in ring {
            let target = *label as usize;
            *label = word_at(map, target);
            if *label == NONE {
                return Ok(None);
            }
            if let Some(classes) = classes {
                worst = worst.max(classes[target]);
            }
        }
    }
    Ok(Some(worst))
}

pub(super) fn canonical_cycle(ring: &[u32], record: &mut Vec<u8>) -> bool {
    let first = ring
        .iter()
        .enumerate()
        .min_by_key(|(_, label)| *label)
        .unwrap()
        .0;
    let (before, from_first) = ring.split_at(first);
    let previous = before.last().unwrap_or_else(|| ring.last().unwrap());
    let next = from_first.get(1).unwrap_or(&ring[0]);
    let reversed = previous < next;
    let mut append = |label: &u32| record.extend_from_slice(&label.to_le_bytes());
    if reversed {
        append(&ring[first]);
        before
            .iter()
            .rev()
            .chain(from_first[1..].iter().rev())
            .for_each(append);
    } else {
        from_first.iter().chain(before).for_each(append);
    }
    reversed
}
