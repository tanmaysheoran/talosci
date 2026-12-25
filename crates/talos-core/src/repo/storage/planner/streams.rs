//! Price and store a file as separated, rearranged streams.

use std::collections::HashSet;

use fastcdc::v2020::FastCDC;
use rayon::prelude::*;

use super::forms::{Shaped, Shaper};
use crate::cas::store::{encode_chunk_frame, Payload};
use crate::cas::{serialize_canonical, ChunkRef, ChunkSource, FsChunkStore, Hash, Layout};
use crate::error::Result;
use crate::streams::planes::Planes;
use crate::streams::recipe::{Recipe, Segment};
use crate::streams::separated::Separated;
use crate::streams::{decode_to, MAX_FRAMING_BYTES, MAX_RECIPE_BYTES};

/// Average chunk sizes to try. Fine chunks reuse more; large files need coarser ones to keep
/// their layouts and chunk counts small.
const AVERAGES: [u32; 2] = [64 * 1024, 256 * 1024];
const LARGE_AVERAGES: [u32; 2] = [256 * 1024, 1024 * 1024];
const LARGE_FILE_BYTES: usize = 512 * 1024 * 1024;

const BATCH: usize = 64;
/// Frames held between pricing and storing a plan. Later ones are compressed again.
const KEPT_FRAME_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn averages(len: usize) -> [u32; 2] {
    if len > LARGE_FILE_BYTES {
        LARGE_AVERAGES
    } else {
        AVERAGES
    }
}

/// One chunk ready to be stored: how to produce its bytes, and what they cost.
struct Chosen {
    chunk: ChunkRef,
    form: Option<Planes>,
    /// Size of a new frame, or zero for a chunk that the store already holds.
    cost: u64,
    frame: Option<Vec<u8>>,
}

/// A separated layout priced against the store without writing to it.
pub(super) struct StreamPlan {
    layout: Layout,
    streams: [Vec<Chosen>; 3],
    recipe: Vec<u8>,
    pub new_bytes: u64,
    pub reuses: bool,
}

#[derive(Default)]
struct Cost {
    seen: HashSet<Hash>,
    new_bytes: u64,
    kept: u64,
    reuses: bool,
}

impl Cost {
    fn add(&mut self, chosen: &mut Chosen) {
        if !self.seen.insert(chosen.chunk.hash) {
            chosen.frame = None;
            return;
        }
        self.reuses |= chosen.cost == 0;
        self.new_bytes += chosen.cost;
        self.kept += chosen.cost;
        if self.kept > KEPT_FRAME_BYTES {
            chosen.frame = None;
        }
    }
}

/// Chunk ranges of consecutive runs, with offsets in the stream they form together.
fn chunks<'a>(
    runs: impl Iterator<Item = &'a [u8]> + 'a,
    average: u32,
) -> impl Iterator<Item = (u64, &'a [u8])> + 'a {
    let mut base = 0u64;
    runs.flat_map(move |run| {
        let start = base;
        base += run.len() as u64;
        FastCDC::new(run, average / 4, average, average * 4)
            .map(move |cut| (start + cut.offset as u64, &run[cut.offset..][..cut.length]))
    })
}

/// Price the streams, or return `None` as soon as they cost more than `limit`.
pub(super) fn price(
    store: &FsChunkStore,
    content_hash: Hash,
    len: usize,
    parts: &Separated<'_>,
    average: u32,
    limit: u64,
) -> Result<Option<StreamPlan>> {
    let mut cost = Cost::default();
    let mut content = Vec::new();
    let mut source = chunks(parts.content.iter().map(|run| run.as_ref()), average);
    loop {
        let batch: Vec<_> = source.by_ref().take(BATCH).collect();
        if batch.is_empty() {
            break;
        }
        let chosen: Vec<_> = batch
            .par_iter()
            .map_init(Shaper::new, |shaper, &(offset, raw)| {
                stored(store, offset, shaper.shape(raw))
            })
            .collect();
        for mut chosen in chosen {
            cost.add(&mut chosen);
            content.push(chosen);
        }
        if cost.new_bytes > limit {
            return Ok(None);
        }
    }
    drop(source);
    let refs = |stream: &[Chosen]| stream.iter().map(|c| c.chunk.clone()).collect::<Vec<_>>();
    let copied = content.iter().all(|chosen| chosen.form.is_none())
        && parts
            .segments
            .iter()
            .all(|segment| matches!(segment, Segment::Content { .. }));
    let mut plan = if copied {
        StreamPlan {
            layout: Layout::raw_cdc(content_hash, len as u64, refs(&content)),
            streams: [Vec::new(), Vec::new(), content],
            recipe: Vec::new(),
            new_bytes: 0,
            reuses: false,
        }
    } else {
        let recipe = Recipe {
            segments: parts.segments.clone(),
            forms: content.iter().map(|chosen| chosen.form).collect(),
        }
        .encode();
        if recipe.len() as u64 > MAX_RECIPE_BYTES || parts.framing.len() as u64 > MAX_FRAMING_BYTES
        {
            return Ok(None);
        }
        let side = |bytes: &[u8]| -> Vec<Chosen> {
            chunks(std::iter::once(bytes), average)
                .map(|(offset, raw)| {
                    let bytes = raw.to_vec();
                    let shaped = Shaped {
                        bytes,
                        form: None,
                        frame: None,
                    };
                    stored(store, offset, shaped)
                })
                .collect()
        };
        let mut streams = [side(&recipe), side(&parts.framing), content];
        for chosen in streams[..2].iter_mut().flatten() {
            cost.add(chosen);
        }
        StreamPlan {
            layout: Layout::adaptive_streams_v1(
                content_hash,
                len as u64,
                [refs(&streams[0]), refs(&streams[1]), refs(&streams[2])],
            )?,
            streams,
            recipe,
            new_bytes: 0,
            reuses: false,
        }
    };
    plan.layout.validate()?;
    plan.new_bytes = cost.new_bytes + serialize_canonical(&plan.layout)?.1.len() as u64;
    plan.reuses = cost.reuses;
    Ok((plan.new_bytes <= limit).then_some(plan))
}

fn stored(store: &FsChunkStore, offset: u64, shaped: Shaped) -> Chosen {
    let Shaped { bytes, form, frame } = shaped;
    let hash = Hash::of_bytes(&bytes);
    let frame = (!store.exists(&hash)).then(|| frame.unwrap_or_else(|| encode_chunk_frame(&bytes)));
    Chosen {
        chunk: ChunkRef {
            hash,
            offset,
            size: bytes.len() as u64,
        },
        form,
        cost: frame.as_ref().map_or(0, |frame| frame.len() as u64),
        frame,
    }
}

impl StreamPlan {
    /// Whether anything is unpacked or rearranged, rather than only cut differently.
    pub fn transforms(&self) -> bool {
        !self.recipe.is_empty()
    }

    #[cfg(test)]
    pub fn forget_frames(&mut self) {
        for chosen in self.streams.iter_mut().flatten() {
            chosen.frame = None;
        }
    }

    /// Store the priced chunks, then prove that they restore the exact input.
    pub fn persist(
        self,
        store: &FsChunkStore,
        parts: &Separated<'_>,
        average: u32,
    ) -> Result<Layout> {
        let mut seen = HashSet::new();
        let recipe = std::iter::once(self.recipe.as_slice());
        let framing = std::iter::once(parts.framing.as_slice());
        let content = parts.content.iter().map(|run| run.as_ref());
        let [recipe_plan, framing_plan, content_plan] = &self.streams;
        let work = chunks(recipe, average)
            .zip(recipe_plan)
            .chain(chunks(framing, average).zip(framing_plan))
            .chain(chunks(content, average).zip(content_plan));
        let work: Vec<_> = work
            .filter(|(_, chosen)| seen.insert(chosen.chunk.hash))
            .collect();
        store.put_all(&work, average as usize, |((_, raw), chosen)| {
            if let Some(frame) = &chosen.frame {
                return Ok((chosen.chunk.hash, Payload::Framed(frame.clone())));
            }
            let bytes = chosen
                .form
                .map_or_else(|| raw.to_vec(), |form| form.apply(raw));
            super::cost::unchanged(bytes, chosen.chunk.hash)
        })?;
        match &self.layout.body {
            crate::cas::LayoutBody::RawCdc { chunks } => crate::cas::polymesh_delta::decode_raw_to(
                &self.layout,
                chunks,
                store,
                &mut std::io::sink(),
            )?,
            _ => decode_to(&self.layout, store, &mut std::io::sink())?,
        }
        Ok(self.layout)
    }
}
