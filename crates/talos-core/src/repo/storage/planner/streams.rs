//! Price and store a file as separated, rearranged streams.

use std::collections::HashSet;

use fastcdc::v2020::FastCDC;
use rayon::prelude::*;

use crate::cas::store::{compressed_frame_len, raw_frame_len};
use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSink, ChunkSource, FsChunkStore, Hash, Layout,
};
use crate::error::{Result, TalosError};
use crate::streams::planes::Planes;
use crate::streams::recipe::{Recipe, Segment};
use crate::streams::unpack::Separated;
use crate::streams::{decode_to, MAX_FRAMING_BYTES, MAX_RECIPE_BYTES};

/// Average chunk sizes to try. Fine chunks reuse more; large files need coarser ones to keep
/// their layouts and chunk counts small.
const AVERAGES: [u32; 2] = [64 * 1024, 256 * 1024];
const LARGE_AVERAGES: [u32; 2] = [256 * 1024, 1024 * 1024];
const LARGE_FILE_BYTES: usize = 512 * 1024 * 1024;

const BATCH: usize = 64;
const SAMPLE_BYTES: usize = 4096;
const SAMPLE_LEVEL: i32 = 1;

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
    /// Frame bytes, or `None` when the chunk does not compress.
    frame: Option<u64>,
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
    reuses: bool,
}

impl Cost {
    fn add(&mut self, store: &FsChunkStore, chosen: &Chosen) {
        if !self.seen.insert(chosen.chunk.hash) {
            return;
        }
        if store.exists(&chosen.chunk.hash) {
            self.reuses = true;
        } else {
            self.new_bytes += chosen
                .frame
                .unwrap_or(raw_frame_len(&[]) + chosen.chunk.size);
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
            .map(|&(offset, raw)| choose(offset, raw))
            .collect();
        for chosen in chosen {
            cost.add(store, &chosen);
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
                .map(|(offset, raw)| plain(offset, raw))
                .collect()
        };
        let streams = [side(&recipe), side(&parts.framing), content];
        for chosen in streams[..2].iter().flatten() {
            cost.add(store, chosen);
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

fn stored(offset: u64, bytes: &[u8], form: Option<Planes>, frame: Option<u64>) -> Chosen {
    Chosen {
        chunk: ChunkRef {
            hash: Hash::of_bytes(bytes),
            offset,
            size: bytes.len() as u64,
        },
        form,
        frame,
    }
}

fn plain(offset: u64, raw: &[u8]) -> Chosen {
    stored(offset, raw, None, compressed_frame_len(raw))
}

/// Pick a rearrangement from the chunk's bytes alone, so equal chunks always store equally.
fn choose(offset: u64, raw: &[u8]) -> Chosen {
    let unchanged = compressed_frame_len(raw);
    if let Some(form) = promising(raw) {
        let planes = form.apply(raw);
        let frame = compressed_frame_len(&planes);
        let cost = |frame: Option<u64>| frame.unwrap_or(raw_frame_len(raw));
        if cost(frame) < cost(unchanged) {
            return stored(offset, &planes, Some(form), frame);
        }
    }
    stored(offset, raw, None, unchanged)
}

/// The rearrangement that compresses two short samples best, if any beats leaving them alone.
fn promising(raw: &[u8]) -> Option<Planes> {
    let mut compressor = zstd::bulk::Compressor::new(SAMPLE_LEVEL).ok()?;
    let samples = if raw.len() <= 2 * SAMPLE_BYTES {
        [raw, &[]]
    } else {
        let quarter = raw.len() / 4;
        [quarter, raw.len() - quarter - SAMPLE_BYTES].map(|at| &raw[at..][..SAMPLE_BYTES])
    };
    let mut measure = |form: Option<Planes>| -> Option<usize> {
        samples.iter().try_fold(0, |total, sample| {
            let packed = match form {
                Some(form) => compressor.compress(&form.apply(sample)),
                None => compressor.compress(sample),
            };
            Some(total + packed.ok()?.len())
        })
    };
    let unchanged = measure(None)?;
    let (size, form) = Planes::all()
        .filter_map(|form| Some((measure(Some(form))?, form)))
        .min_by_key(|(size, _)| *size)?;
    (size < unchanged).then_some(form)
}

impl StreamPlan {
    /// Whether anything is unpacked or rearranged, rather than only cut differently.
    pub fn transforms(&self) -> bool {
        !self.recipe.is_empty()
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
        let mut work = work.filter(|(_, chosen)| seen.insert(chosen.chunk.hash));
        loop {
            let batch: Vec<_> = work.by_ref().take(BATCH).collect();
            if batch.is_empty() {
                break;
            }
            batch
                .par_iter()
                .try_for_each(|((_, raw), chosen)| match chosen.form {
                    Some(form) => put(store, chosen, &form.apply(raw)),
                    None => put(store, chosen, raw),
                })?;
        }
        drop(work);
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

fn put(store: &FsChunkStore, chosen: &Chosen, bytes: &[u8]) -> Result<()> {
    if chosen.frame.is_none() {
        return store.put_incompressible(&chosen.chunk.hash, bytes);
    }
    if store.put(bytes)?.hash != chosen.chunk.hash {
        return Err(TalosError::InvalidOperation(
            "file changed while it was being stored".into(),
        ));
    }
    Ok(())
}
