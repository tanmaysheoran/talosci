//! Separate a file into framing and content.

use std::borrow::Cow;
use std::ops::Range;

use super::recipe::Segment;
use super::references::{separate, References};
use super::unpack::{Unpacked, ISOLATED_BYTES};

/// Shorter gaps between unpacked streams are framing rather than content.
const FRAMING_BYTES: usize = 1024;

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
