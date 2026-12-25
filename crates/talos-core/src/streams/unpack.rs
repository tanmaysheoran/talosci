//! Locate compressed streams that can be reproduced exactly, and separate a file into streams.

use std::borrow::Cow;
use std::ops::Range;

use rayon::prelude::*;

use super::base64;
use super::deflate::identify;
use super::recipe::Segment;
use super::references::{separate, References};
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
/// Shorter gaps between unpacked streams are framing rather than content.
const FRAMING_BYTES: usize = 1024;
/// Content at least this long is chunked on its own instead of with its neighbors.
const ISOLATED_BYTES: usize = 16 * 1024;

/// Bytes that `segment` reproduces from `raw`.
pub(crate) struct Unpacked {
    range: Range<usize>,
    raw: Vec<u8>,
    segment: Segment,
}

fn limit(packed: usize) -> usize {
    (packed.saturating_mul(MAX_RATIO)).min(MAX_UNPACKED_BYTES as usize)
}

/// Find reproducible streams: whole `payloads` first, then zlib and gzip streams between them, then
/// Base64 text in what is left.
pub(crate) fn find(bytes: &[u8], payloads: &[Range<usize>]) -> Vec<Unpacked> {
    let mut budget = BUDGET_BYTES;
    let mut inflated = whole(bytes, payloads, &mut budget);
    let mut covered = 0;
    let mut wrapped = Vec::new();
    let mut false_starts = 0;
    let ends = inflated.iter().map(|(range, _)| range.clone());
    for next in ends.chain(std::iter::once(bytes.len()..bytes.len())) {
        embedded(
            bytes,
            covered..next.start,
            &mut budget,
            &mut false_starts,
            &mut wrapped,
        );
        covered = next.end;
    }
    inflated.append(&mut wrapped);
    inflated.sort_unstable_by_key(|(range, _)| range.start);

    let mut hint = None;
    let mut found = Vec::new();
    let mut inflated = inflated.into_iter();
    let reproduce = |range: Range<usize>, raw: Vec<u8>, hint| {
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

/// A file separated into streams. Content is a sequence of runs that chunks never span.
pub(crate) struct Separated<'a> {
    pub segments: Vec<Segment>,
    pub framing: Vec<u8>,
    pub content: Vec<Cow<'a, [u8]>>,
    /// Whether the last run collects short neighbors.
    collecting: bool,
}

impl<'a> Separated<'a> {
    /// Separate text whose lines refer to each other by number, if it does.
    pub fn references(bytes: &[u8]) -> Option<Self> {
        let References {
            segments,
            text,
            numbers,
        } = separate(bytes)?;
        Some(Self {
            segments,
            framing: numbers,
            content: vec![Cow::Owned(text)],
            collecting: false,
        })
    }

    /// `edges` are sorted offsets where stored content should start a new run.
    pub fn new(bytes: &'a [u8], streams: Vec<Unpacked>, edges: &[usize]) -> Self {
        let mut parts = Self {
            segments: Vec::with_capacity(streams.len() * 2 + 1),
            framing: Vec::new(),
            content: Vec::new(),
            collecting: false,
        };
        let packed = !streams.is_empty();
        let mut at = 0;
        for stream in streams {
            parts.gap(bytes, at..stream.range.start, edges, packed);
            at = stream.range.end;
            parts.segments.push(stream.segment);
            parts.push(Cow::Owned(stream.raw));
        }
        parts.gap(bytes, at..bytes.len(), edges, packed);
        parts
    }

    fn gap(&mut self, bytes: &'a [u8], range: Range<usize>, edges: &[usize], packed: bool) {
        if range.is_empty() {
            return;
        }
        let len = range.len() as u64;
        if packed && range.len() < FRAMING_BYTES {
            self.framing.extend_from_slice(&bytes[range]);
            self.segments.push(Segment::Framing { len });
            return;
        }
        self.segments.push(Segment::Content { len });
        let mut start = range.start;
        let inside = edges.partition_point(|&edge| edge <= start);
        let ends = edges[inside..]
            .iter()
            .copied()
            .take_while(|&edge| edge < range.end);
        for end in ends.chain([range.end]) {
            if end > start {
                self.push(Cow::Borrowed(&bytes[start..end]));
                start = end;
            }
        }
    }

    fn push(&mut self, bytes: Cow<'a, [u8]>) {
        let short = bytes.len() < ISOLATED_BYTES;
        match self.content.last_mut() {
            Some(run) if short && self.collecting => run.to_mut().extend_from_slice(&bytes),
            _ => self.content.push(bytes),
        }
        self.collecting = short;
    }
}
