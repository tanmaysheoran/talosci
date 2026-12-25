//! Choose how a chunk is rearranged before it is compressed.

use zstd::bulk::Compressor;

use crate::cas::store::encode_chunk_frame;
use crate::streams::planes::Planes;

const SAMPLE_BYTES: usize = 6 * 1024;
const SAMPLE_LEVEL: i32 = 1;
/// Record widths tried with differences, and forms compared on the second sample.
const DELTA_WIDTHS: usize = 2;
const FINALISTS: usize = 3;
/// A sampled size below this share of the unchanged sample settles the choice.
const CLEAR_PERCENT: usize = 85;

/// Bytes of a stream that stand for the rest of it.
const PROBE_BYTES: usize = 64 * 1024;
/// The largest share of its packed size that a stream may take once it is unpacked.
const WORTH_PERCENT: u64 = 70;

/// Bytes to store for a chunk, with their frame if choosing them already produced it.
pub(super) struct Shaped {
    pub bytes: Vec<u8>,
    pub form: Option<Planes>,
    pub frame: Option<Vec<u8>>,
}

pub(super) struct Shaper(Option<Compressor<'static>>);

impl Shaper {
    pub fn new() -> Self {
        Self(Compressor::new(SAMPLE_LEVEL).ok())
    }

    /// Rearrange a chunk by its bytes alone, so that equal chunks are always stored equally.
    pub fn shape(&mut self, raw: &[u8]) -> Shaped {
        let Some((form, clear)) = self.pick(raw) else {
            return Shaped {
                bytes: raw.to_vec(),
                form: None,
                frame: None,
            };
        };
        let bytes = form.apply(raw);
        if clear {
            return Shaped {
                bytes,
                form: Some(form),
                frame: None,
            };
        }
        let unchanged = raw.to_vec();
        let frames = [&bytes, &unchanged].map(|bytes| encode_chunk_frame(bytes));
        let [rearranged, plain] = frames;
        if rearranged.len() < plain.len() {
            return Shaped {
                bytes,
                form: Some(form),
                frame: Some(rearranged),
            };
        }
        Shaped {
            bytes: unchanged,
            form: None,
            frame: Some(plain),
        }
    }

    /// The form that compresses two short samples best, if any beats leaving them alone, and
    /// whether it wins clearly.
    fn pick(&mut self, raw: &[u8]) -> Option<(Planes, bool)> {
        let (first, second) = if raw.len() <= 2 * SAMPLE_BYTES {
            (raw, &raw[..0])
        } else {
            let quarter = raw.len() / 4;
            let sample = |at: usize| &raw[at..][..SAMPLE_BYTES];
            (sample(quarter), sample(raw.len() - quarter - SAMPLE_BYTES))
        };
        let mut unchanged = self.measure(first)?;
        let mut sizes = Vec::with_capacity(Planes::all().count());
        for form in Planes::all().filter(|form| !form.delta()) {
            sizes.push((self.measure(&form.apply(first))?, form));
        }
        sizes.sort_by_key(|(size, _)| *size);
        for at in 0..DELTA_WIDTHS.min(sizes.len()) {
            let form = sizes[at].1.with_delta();
            sizes.push((self.measure(&form.apply(first))?, form));
        }
        sizes.sort_by_key(|(size, _)| *size);
        sizes.truncate(FINALISTS);
        if !second.is_empty() {
            unchanged += self.measure(second)?;
            for (size, form) in &mut sizes {
                *size += self.measure(&form.apply(second))?;
            }
        }
        let (size, form) = sizes.into_iter().min_by_key(|(size, _)| *size)?;
        (size < unchanged).then_some((form, size * 100 < unchanged * CLEAR_PERCENT))
    }

    fn measure(&mut self, sample: &[u8]) -> Option<usize> {
        Some(self.0.as_mut()?.compress(sample).ok()?.len())
    }
}

/// Whether unpacking saves enough to recompress `raw` into `packed` bytes on every restore.
pub(super) fn worth_unpacking(raw: &[u8], packed: usize) -> bool {
    let len = raw.len().min(PROBE_BYTES);
    let probe = &raw[(raw.len() - len) / 2..][..len];
    let shaped = Shaper::new().shape(probe);
    let frame = shaped
        .frame
        .unwrap_or_else(|| encode_chunk_frame(&shaped.bytes));
    let unpacked = frame.len() as u64 * raw.len() as u64 / len.max(1) as u64;
    unpacked * 100 <= packed as u64 * WORTH_PERCENT
}

#[cfg(test)]
#[path = "forms_tests.rs"]
mod tests;
