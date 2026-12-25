//! The instruction stream of an `adaptive-streams-v1` layout.

use super::deflate::{plausible, Profile};
use super::planes::Planes;
use super::{bad, base64, references, MAX_UNPACKED_BYTES};
use crate::error::Result;
use crate::mesh::bits::{decode_varint, encode_varint};

const FRAMING: u8 = 0;
const CONTENT: u8 = 1;
const DEFLATE: u8 = 2;
const REFERENCES: u8 = 3;
const BASE64: u8 = 4;

/// The next bytes of the original file and the stream that supplies them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Segment {
    /// Copy from the framing stream.
    Framing { len: u64 },
    /// Copy from the content stream.
    Content { len: u64 },
    /// Compress `raw` content bytes back into exactly `packed` bytes.
    Deflate {
        profile: Profile,
        raw: u64,
        packed: u64,
    },
    /// Put `numbers` framing bytes of references back into `text` content bytes.
    References {
        base: u64,
        text: u64,
        numbers: u64,
        len: u64,
    },
    /// Encode `raw` content bytes as Base64 text.
    Base64 { raw: u64 },
}

impl Segment {
    /// Framing and content bytes that this segment reads, then the bytes it writes.
    pub fn sizes(&self) -> (u64, u64, u64) {
        match *self {
            Self::Framing { len } => (len, 0, len),
            Self::Content { len } => (0, len, len),
            Self::Deflate { raw, packed, .. } => (0, raw, packed),
            Self::References {
                text, numbers, len, ..
            } => (numbers, text, len),
            Self::Base64 { raw } => (0, raw, base64::encoded_len(raw)),
        }
    }
}

/// Segments in file order, then how each content chunk was rearranged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Recipe {
    pub segments: Vec<Segment>,
    pub forms: Vec<Option<Planes>>,
}

/// Bytes that a recipe takes from each stream and writes to the file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    pub framing: u64,
    pub content: u64,
    pub output: u64,
}

impl Recipe {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        encode_varint(self.segments.len() as u64, &mut out);
        for segment in &self.segments {
            match *segment {
                Segment::Framing { len } => {
                    out.push(FRAMING);
                    encode_varint(len, &mut out);
                }
                Segment::Content { len } => {
                    out.push(CONTENT);
                    encode_varint(len, &mut out);
                }
                Segment::Deflate {
                    profile,
                    raw,
                    packed,
                } => {
                    out.extend([DEFLATE, profile.to_byte()]);
                    encode_varint(raw, &mut out);
                    encode_varint(packed, &mut out);
                }
                Segment::References {
                    base,
                    text,
                    numbers,
                    len,
                } => {
                    out.push(REFERENCES);
                    for value in [base, text, numbers, len] {
                        encode_varint(value, &mut out);
                    }
                }
                Segment::Base64 { raw } => {
                    out.push(BASE64);
                    encode_varint(raw, &mut out);
                }
            }
        }
        out.extend(
            self.forms
                .iter()
                .map(|form| form.map_or(0, Planes::to_byte)),
        );
        out
    }

    /// Parse a recipe whose layout lists `chunks` content chunks.
    pub fn decode(bytes: &[u8], chunks: usize) -> Result<Self> {
        let mut at = 0;
        let count = decode_varint(bytes, &mut at)?;
        let mut segments = Vec::new();
        for _ in 0..count {
            let op = take(bytes, &mut at)?;
            segments.push(match op {
                FRAMING => Segment::Framing {
                    len: length(bytes, &mut at)?,
                },
                CONTENT => Segment::Content {
                    len: length(bytes, &mut at)?,
                },
                DEFLATE => {
                    let profile = Profile::from_byte(take(bytes, &mut at)?)
                        .ok_or_else(|| bad("unknown compression profile"))?;
                    let raw = length(bytes, &mut at)?;
                    if raw > MAX_UNPACKED_BYTES {
                        return Err(bad("compressed segment is too large"));
                    }
                    let packed = length(bytes, &mut at)?;
                    if !plausible(raw, packed) {
                        return Err(bad("compressed segment is longer than its content"));
                    }
                    Segment::Deflate {
                        profile,
                        raw,
                        packed,
                    }
                }
                REFERENCES => {
                    let base = decode_varint(bytes, &mut at)?;
                    let text = length(bytes, &mut at)?;
                    let numbers = decode_varint(bytes, &mut at)?;
                    let len = length(bytes, &mut at)?;
                    if !references::plausible(base, text, numbers, len) {
                        return Err(bad("reference block sizes"));
                    }
                    Segment::References {
                        base,
                        text,
                        numbers,
                        len,
                    }
                }
                BASE64 => {
                    let raw = length(bytes, &mut at)?;
                    if raw > u64::MAX / 2 {
                        return Err(bad("segment sizes overflow"));
                    }
                    Segment::Base64 { raw }
                }
                _ => return Err(bad("unknown segment")),
            });
        }
        let forms = &bytes[at..];
        if forms.len() != chunks {
            return Err(bad("chunk count does not match the recipe"));
        }
        let forms = forms
            .iter()
            .map(|&byte| match byte {
                0 => Ok(None),
                _ => Planes::from_byte(byte)
                    .map(Some)
                    .ok_or_else(|| bad("unknown chunk form")),
            })
            .collect::<Result<_>>()?;
        Ok(Self { segments, forms })
    }

    pub fn totals(&self) -> Result<Totals> {
        let mut totals = Totals::default();
        for segment in &self.segments {
            let (framing, content, output) = segment.sizes();
            for (total, more) in [
                (&mut totals.framing, framing),
                (&mut totals.content, content),
                (&mut totals.output, output),
            ] {
                *total = total
                    .checked_add(more)
                    .ok_or_else(|| bad("segment sizes overflow"))?;
            }
        }
        Ok(totals)
    }
}

fn take(bytes: &[u8], at: &mut usize) -> Result<u8> {
    let byte = *bytes.get(*at).ok_or_else(|| bad("truncated recipe"))?;
    *at += 1;
    Ok(byte)
}

fn length(bytes: &[u8], at: &mut usize) -> Result<u64> {
    match decode_varint(bytes, at)? {
        0 => Err(bad("empty segment")),
        len => Ok(len),
    }
}
