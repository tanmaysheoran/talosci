use std::ops::Range;

use crate::cas::{chunk_ranges, ChunkSlice};

pub(super) const MIN_ISOLATED_BYTES: usize = 16 * 1024;

const RECORD_GROUP_BYTES: usize = 32 * 1024;

/// Boundaries found in a container, as offsets into the original file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Regions {
    /// Opaque contents likely to survive a rewrite. Large ones get their own chunks.
    pub payloads: Vec<Range<usize>>,
    /// Starts of small records. Neighbors are grouped before a cut is made here.
    pub records: Vec<usize>,
    /// Offsets that always separate two chunks.
    pub breaks: Vec<usize>,
}

impl Regions {
    /// Cover the whole file with ordered chunks, or decline boundaries that do not fit it.
    pub(super) fn slices(&self, bytes: &[u8]) -> Option<Vec<ChunkSlice>> {
        let mut cuts: Vec<(usize, bool)> = self.records.iter().map(|&at| (at, false)).collect();
        cuts.extend(self.breaks.iter().map(|&at| (at, true)));
        for payload in &self.payloads {
            if payload.start > payload.end {
                return None;
            }
            let isolated = payload.len() >= MIN_ISOLATED_BYTES;
            cuts.extend([(payload.start, isolated), (payload.end, isolated)]);
        }
        cuts.sort_unstable();
        if cuts.last().is_some_and(|&(at, _)| at > bytes.len()) {
            return None;
        }
        cuts.push((bytes.len(), true));

        let mut slices = Vec::new();
        let mut start = 0;
        for (at, always) in cuts {
            if at == start || !(always || at - start >= RECORD_GROUP_BYTES) {
                continue;
            }
            slices.extend(
                chunk_ranges(&bytes[start..at])
                    .into_iter()
                    .map(|slice| ChunkSlice {
                        offset: start + slice.offset,
                        length: slice.length,
                    }),
            );
            start = at;
        }
        (slices.len() > 1).then_some(slices)
    }

    /// Sorted offsets where a large payload or a mandatory break separates contents.
    pub(super) fn edges(&self) -> Vec<usize> {
        let payloads = self.payloads.iter();
        let mut edges: Vec<_> = payloads
            .filter(|payload| payload.len() >= MIN_ISOLATED_BYTES)
            .flat_map(|payload| [payload.start, payload.end])
            .chain(self.breaks.iter().copied())
            .collect();
        edges.sort_unstable();
        edges.dedup();
        edges
    }
}

pub(super) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let raw = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(raw.try_into().ok()?))
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let raw = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(raw.try_into().ok()?))
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let raw = bytes.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(raw.try_into().ok()?))
}
