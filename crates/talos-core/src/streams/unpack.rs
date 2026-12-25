//! Locate compressed streams that can be reproduced exactly.

use std::ops::Range;

use rayon::prelude::*;

use super::base64;
use super::deflate::{identify, Profile};
use super::recipe::Segment;
use super::MAX_UNPACKED_BYTES;
use crate::formats::{inflate_raw, inflate_zlib};

/// Unpacked bytes held in memory for one file. Later streams stay packed.
const BUDGET_BYTES: usize = 512 * 1024 * 1024;
/// Streams expanding further than this already store well, and could exhaust memory.
const MAX_RATIO: usize = 64;
/// Packed bytes inflated together before the budget is checked.
const BATCH_BYTES: usize = 8 * 1024 * 1024;
const MIN_PACKED_BYTES: usize = 64;
/// Headers that turned out not to start a stream before the search gives up.
const MAX_FALSE_STARTS: usize = 65_536;
/// Content at least this long is chunked on its own instead of with its neighbors.
pub(super) const ISOLATED_BYTES: usize = 16 * 1024;

/// Bytes that `segment` reproduces from `raw`.
pub(crate) struct Unpacked {
    pub(super) range: Range<usize>,
    pub(super) raw: Vec<u8>,
    pub(super) segment: Segment,
}

fn limit(packed: usize) -> usize {
    (packed.saturating_mul(MAX_RATIO)).min(MAX_UNPACKED_BYTES as usize)
}

/// Find reproducible streams: whole `payloads` first, then zlib and gzip streams between them, then
/// Base64 text in what is left.
///
/// A long array that follows its own length is usually rewritten whole, so unpacking it can only
/// help by compressing better. It stays packed unless it is `worth` unpacking.
pub(crate) fn find(
    bytes: &[u8],
    payloads: &[Range<usize>],
    worth: impl Fn(&[u8], usize) -> bool + Sync,
) -> Vec<Unpacked> {
    let mut budget = BUDGET_BYTES;
    let arrays = prefixed(bytes, payloads);
    let mut inflated = whole(bytes, arrays.as_deref().unwrap_or(payloads), &mut budget);
    let mut covered = 0;
    let mut wrapped = Vec::new();
    let mut false_starts = 0;
    let ends: Vec<_> = inflated.iter().map(|(range, _)| range.clone()).collect();
    for next in ends
        .into_iter()
        .chain(std::iter::once(bytes.len()..bytes.len()))
    {
        embedded(
            bytes,
            covered..next.start,
            &mut budget,
            &mut false_starts,
            &mut wrapped,
        );
        covered = next.end;
    }
    let mut found = Vec::new();
    if arrays.is_some() {
        let keep: Vec<_> = inflated
            .par_iter()
            .map(|(range, raw)| range.len() >= ISOLATED_BYTES && !worth(raw, range.len()))
            .collect();
        let mut keep = keep.into_iter();
        inflated.retain(|(range, _)| {
            let keep = keep.next() == Some(true);
            if keep {
                found.push(Unpacked {
                    range: range.clone(),
                    raw: bytes[range.clone()].to_vec(),
                    segment: Segment::Content {
                        len: range.len() as u64,
                    },
                });
            }
            !keep
        });
    }
    inflated.append(&mut wrapped);
    inflated.sort_unstable_by_key(|(range, _)| range.start);
    let mut hint = None;
    let mut inflated = inflated.into_iter();
    let reproduce = |range: Range<usize>, raw: Vec<u8>, hint| {
        let hint = recorded(bytes, range.start).or(hint);
        let profile = identify(&raw, &bytes[range.clone()], hint)?;
        let segment = Segment::Deflate {
            profile,
            raw: raw.len() as u64,
            packed: range.len() as u64,
        };
        let stream = Unpacked {
            range,
            raw,
            segment,
        };
        Some((stream, profile))
    };
    for (range, raw) in inflated.by_ref() {
        if let Some((stream, profile)) = reproduce(range, raw, None) {
            hint = Some(profile);
            found.push(stream);
            break;
        }
    }
    let rest: Vec<_> = inflated.collect();
    found.par_extend(
        rest.into_par_iter()
            .filter_map(|(range, raw)| Some(reproduce(range, raw, hint)?.0)),
    );
    found.sort_unstable_by_key(|stream| stream.range.start);
    let mut encoded = encoded(bytes, &found, &mut budget);
    if !encoded.is_empty() {
        found.append(&mut encoded);
        found.sort_unstable_by_key(|stream| stream.range.start);
    }
    found
}

/// Base64 text between the streams already `found`.
fn encoded(bytes: &[u8], found: &[Unpacked], budget: &mut usize) -> Vec<Unpacked> {
    let mut covered = 0;
    let mut texts = Vec::new();
    let ends = found.iter().map(|stream| stream.range.clone());
    for next in ends.chain(std::iter::once(bytes.len()..bytes.len())) {
        texts.append(&mut base64::runs(bytes, covered..next.start));
        covered = next.end;
    }
    texts.retain(|text| {
        let fits = text.len() <= *budget;
        *budget -= if fits { text.len() } else { 0 };
        fits
    });
    texts
        .into_par_iter()
        .filter_map(|range| {
            let raw = base64::decode(&bytes[range.clone()])?;
            let segment = Segment::Base64 {
                raw: raw.len() as u64,
            };
            Some(Unpacked {
                range,
                raw,
                segment,
            })
        })
        .collect()
}

/// The usual profile for the level that a zlib header right before `start` records.
fn recorded(bytes: &[u8], start: usize) -> Option<Profile> {
    let before = &bytes[start.checked_sub(2)?..start];
    header(before).filter(|_| before[0] == 0x78)?;
    Profile::from_byte([1, 5, 6, 9][usize::from(before[1] >> 6)])
}

/// Likely zlib streams that follow their own length, as in FBX arrays. Knowing where they end lets
/// them be inflated in parallel.
fn prefixed(bytes: &[u8], payloads: &[Range<usize>]) -> Option<Vec<Range<usize>>> {
    if !payloads.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    let mut at = 4;
    while let Some(next) = bytes
        .get(at..)
        .and_then(|rest| rest.iter().position(|&byte| byte == 0x78))
    {
        at += next;
        let len = u32::from_le_bytes(bytes[at - 4..at].try_into().expect("four bytes")) as usize;
        let end = at.saturating_add(len);
        if len >= MIN_PACKED_BYTES + 6 && end <= bytes.len() && header(&bytes[at..]).is_some() {
            found.push(at + 2..end - 4);
            at = end;
        } else {
            at += 1;
        }
    }
    Some(found)
}

type Inflated = (Range<usize>, Vec<u8>);

fn whole(bytes: &[u8], payloads: &[Range<usize>], budget: &mut usize) -> Vec<Inflated> {
    let mut sorted: Vec<_> = payloads
        .iter()
        .filter(|range| range.len() >= MIN_PACKED_BYTES && range.end <= bytes.len())
        .cloned()
        .collect();
    sorted.sort_unstable_by_key(|range| (range.start, range.end));
    let mut end = 0;
    sorted.retain(|range| {
        let separate = range.start >= end;
        end = end.max(range.end);
        separate
    });
    let mut found = Vec::new();
    let mut rest = sorted.as_slice();
    while !rest.is_empty() {
        let mut packed = 0;
        let count = rest
            .iter()
            .take_while(|range| {
                let first = packed == 0;
                packed += range.len();
                first || packed <= BATCH_BYTES
            })
            .count();
        let (batch, later) = rest.split_at(count);
        rest = later;
        let inflated: Vec<_> = batch
            .par_iter()
            .map(|range| {
                let (raw, used) = inflate_raw(&bytes[range.clone()], limit(range.len()))?;
                (used == range.len() && !raw.is_empty()).then_some(raw)
            })
            .collect();
        for (range, raw) in batch.iter().zip(inflated) {
            let Some(raw) = raw else { continue };
            if raw.len() > *budget {
                return found;
            }
            *budget -= raw.len();
            found.push((range.clone(), raw));
        }
    }
    found
}

fn embedded(
    bytes: &[u8],
    span: Range<usize>,
    budget: &mut usize,
    false_starts: &mut usize,
    found: &mut Vec<Inflated>,
) {
    let mut at = span.start;
    while span.end - at >= MIN_PACKED_BYTES && *false_starts < MAX_FALSE_STARTS {
        let window = &bytes[at..span.end];
        let Some(next) = window.iter().position(|&byte| byte == 0x78 || byte == 0x1f) else {
            return;
        };
        at += next;
        let window = &bytes[at..span.end];
        let Some(start) = header(window) else {
            at += 1;
            continue;
        };
        let most = limit(window.len()).min(*budget);
        let stream = if window[0] == 0x78 {
            inflate_zlib(window, most).map(|(raw, used)| (raw, used - 4))
        } else {
            inflate_raw(&window[start..], most).map(|(raw, used)| (raw, start + used))
        };
        match stream {
            Some((raw, end)) if end - start >= MIN_PACKED_BYTES && !raw.is_empty() => {
                *budget -= raw.len();
                found.push((at + start..at + end, raw));
                at += end;
            }
            Some((_, end)) => at += end,
            None => {
                *false_starts += 1;
                at += 1;
            }
        }
    }
}

/// Length of a plausible zlib or gzip header at the start of `bytes`.
fn header(bytes: &[u8]) -> Option<usize> {
    let flags = usize::from(*bytes.get(1)?);
    if bytes[0] == 0x78 {
        return ((0x7800 + flags) % 31 == 0 && flags & 0x20 == 0).then_some(2);
    }
    if flags != 0x8b || *bytes.get(2)? != 8 || *bytes.get(3)? > 0x1f {
        return None;
    }
    let flags = bytes[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let extra = bytes.get(at..at + 2)?;
        at += 2 + usize::from(u16::from_le_bytes([extra[0], extra[1]]));
    }
    for name in [8, 16] {
        if flags & name != 0 {
            at += bytes.get(at..)?.iter().position(|&byte| byte == 0)? + 1;
        }
    }
    at += usize::from(flags & 2);
    (at < bytes.len()).then_some(at)
}
