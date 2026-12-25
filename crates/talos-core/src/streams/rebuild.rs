use std::borrow::Cow;
use std::io::Write;
use std::path::Path;

use rayon::prelude::*;

use super::planes::Planes;
use super::recipe::{Recipe, Segment};
use super::{bad, base64, deflate, references};
use crate::cas::{ChunkRef, ChunkSource, Hash, Layout};
use crate::error::{Result, TalosError};

/// Input and output bytes gathered before a parallel step.
const WINDOW_BYTES: u64 = 64 * 1024 * 1024;
/// Long copies and Base64 text are divided so that they never enlarge a window. Base64 text may
/// only be divided at a multiple of three bytes.
const COPY_BYTES: u64 = 3 * 1024 * 1024;

/// Content bytes in stream order, fetched and restored one window at a time.
struct Content<'a, S: ?Sized> {
    source: &'a S,
    chunks: &'a [ChunkRef],
    forms: &'a [Option<Planes>],
    ready: Vec<u8>,
}

impl<S: ChunkSource + ?Sized> Content<'_, S> {
    /// Make at least `len` bytes ready.
    fn fill(&mut self, len: usize) -> Result<()> {
        let mut count = 0;
        let mut total = self.ready.len() as u64;
        while total < len as u64 {
            let chunk = self
                .chunks
                .get(count)
                .ok_or_else(|| bad("content ends early"))?;
            total += chunk.size;
            count += 1;
        }
        let (chunks, later) = self.chunks.split_at(count);
        let (forms, later_forms) = self.forms.split_at(count);
        (self.chunks, self.forms) = (later, later_forms);
        let restored = chunks
            .par_iter()
            .zip(forms)
            .map(|(chunk, form)| {
                let stored = self.source.get(&chunk.hash)?;
                if stored.len() as u64 != chunk.size {
                    return Err(bad("content chunk size mismatch"));
                }
                Ok(match form {
                    Some(form) => form.undo(&stored),
                    None => stored,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        self.ready.reserve(total as usize - self.ready.len());
        for bytes in restored {
            self.ready.extend_from_slice(&bytes);
        }
        Ok(())
    }
}

/// Stream the original bytes to `out`. The content hash is only known to match once this returns,
/// so callers must not publish partial output.
pub(crate) fn decode_to<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    out: &mut impl Write,
) -> Result<()> {
    let parts = layout.split_adaptive_streams()?;
    let recipe = Recipe::decode(&source.get_stream(parts.recipe)?, parts.content.len())?;
    let totals = recipe.totals()?;
    if totals.output != layout.size_bytes
        || totals.framing != parts.framing_size
        || totals.content != parts.content_size
    {
        return Err(bad("segments do not cover their streams"));
    }
    let framing = source.get_stream(parts.framing)?;
    let mut framing = framing.as_slice();
    let mut content = Content {
        source,
        chunks: parts.content,
        forms: &recipe.forms,
        ready: Vec::new(),
    };
    let mut hasher = blake3::Hasher::new();
    let mut window = Vec::new();
    let mut weight = 0;
    let mut segments = recipe.segments.iter().copied().flat_map(divide).peekable();
    while let Some(segment) = segments.next() {
        window.push(segment);
        let (from_side, from_content, output) = segment.sizes();
        weight += from_side + from_content + output;
        if weight >= WINDOW_BYTES || segments.peek().is_none() {
            let used = run(&window, &mut framing, &mut content, |bytes| {
                hasher.update(bytes);
                out.write_all(bytes)?;
                Ok(())
            })?;
            content.ready.drain(..used);
            window.clear();
            weight = 0;
        }
    }
    let actual = Hash(*hasher.finalize().as_bytes());
    if actual != layout.content_hash {
        return Err(TalosError::ContentHashMismatch {
            expected: layout.content_hash.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(())
}

fn divide(segment: Segment) -> impl Iterator<Item = Segment> {
    let (len, step) = match segment {
        Segment::Content { len } | Segment::Base64 { raw: len } => (len, COPY_BYTES),
        _ => (1, 1),
    };
    (0..len.div_ceil(step)).map(move |i| {
        let part = (len - i * step).min(step);
        match segment {
            Segment::Content { .. } => Segment::Content { len: part },
            Segment::Base64 { .. } => Segment::Base64 { raw: part },
            other => other,
        }
    })
}

/// Rebuild one window in parallel, write it in file order and return the content bytes used.
fn run<S: ChunkSource + ?Sized>(
    window: &[Segment],
    framing: &mut &[u8],
    content: &mut Content<'_, S>,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<usize> {
    let needed = window
        .iter()
        .map(|segment| segment.sizes().1 as usize)
        .sum();
    content.fill(needed)?;
    let mut ready = content.ready.as_slice();
    let mut side: &[u8] = framing;
    let before = side.len();
    let inputs: Vec<_> = window
        .iter()
        .map(|segment| {
            let (from_side, from_content, _) = segment.sizes();
            let (framing, rest) = side.split_at(from_side as usize);
            side = rest;
            let (content, rest) = ready.split_at(from_content as usize);
            ready = rest;
            (segment, framing, content)
        })
        .collect();
    *framing = &framing[before - side.len()..];
    let outputs = inputs
        .into_par_iter()
        .with_max_len(1)
        .map(|(segment, framing, content)| match *segment {
            Segment::Framing { .. } => Ok(Cow::Borrowed(framing)),
            Segment::Content { .. } => Ok(Cow::Borrowed(content)),
            Segment::Deflate {
                profile, packed, ..
            } => deflate::compress(content, profile, packed as usize)
                .map(Cow::Owned)
                .ok_or_else(|| bad("content does not compress to the recorded size")),
            Segment::References { base, len, .. } => {
                references::join(content, framing, base, len as usize)
                    .map(Cow::Owned)
                    .ok_or_else(|| bad("references do not fit their text"))
            }
            Segment::Base64 { .. } => Ok(Cow::Owned(base64::encode(content))),
        })
        .collect::<Result<Vec<_>>>()?;
    outputs.iter().try_for_each(|bytes| write(bytes))?;
    Ok(needed)
}

pub(crate) fn decode_bytes<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
) -> Result<Vec<u8>> {
    layout.split_adaptive_streams()?;
    let mut bytes = Vec::new();
    usize::try_from(layout.size_bytes)
        .ok()
        .and_then(|size| bytes.try_reserve_exact(size).ok())
        .ok_or_else(|| bad("file is too large to decode in memory"))?;
    decode_to(layout, source, &mut bytes)?;
    Ok(bytes)
}

/// Publish through a synced temporary sibling; an error leaves `dest` untouched.
pub(crate) fn decode_file<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    dest: &Path,
) -> Result<()> {
    crate::cas::polymesh_delta::write_atomic(dest, |tmp| decode_to(layout, source, tmp))
}
