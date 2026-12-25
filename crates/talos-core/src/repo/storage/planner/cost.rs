use std::collections::HashSet;

use rayon::prelude::*;

use crate::cas::polymesh_delta::decode_raw_to;
use crate::cas::store::{compressed_frame_len, raw_frame_len};
use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSink, ChunkSlice, ChunkSource, FsChunkStore, Hash, Layout,
};
use crate::error::{Result, TalosError};

/// A `raw-cdc` layout priced against the store without writing to it.
pub(super) struct Priced {
    layout: Layout,
    chunks: Vec<ChunkRef>,
    incompressible: HashSet<Hash>,
    /// New chunk frames, each distinct chunk once, plus the serialized layout.
    pub new_bytes: u64,
    /// Whether the store already held at least one of the chunks.
    pub reuses: bool,
}

fn batch_len() -> usize {
    rayon::current_num_threads().min(4)
}

/// Price `slices`, or return `None` as soon as they cost strictly more than `limit`.
pub(super) fn price(
    store: &FsChunkStore,
    content_hash: Hash,
    bytes: &[u8],
    mut slices: impl Iterator<Item = ChunkSlice>,
    limit: u64,
) -> Result<Option<Priced>> {
    let mut chunks = Vec::new();
    let mut seen = HashSet::new();
    let mut incompressible = HashSet::new();
    let mut new_bytes = 0u64;
    let mut reuses = false;
    loop {
        let batch: Vec<_> = slices.by_ref().take(batch_len()).collect();
        if batch.is_empty() {
            break;
        }
        let priced: Vec<_> = batch
            .par_iter()
            .map(|slice| {
                let raw = &bytes[slice.offset..][..slice.length];
                let hash = Hash::of_bytes(raw);
                let frame = if store.exists(&hash) {
                    Some(0)
                } else {
                    compressed_frame_len(raw)
                };
                let chunk = ChunkRef {
                    hash,
                    offset: slice.offset as u64,
                    size: slice.length as u64,
                };
                (chunk, frame, raw_frame_len(raw))
            })
            .collect();
        for (chunk, frame, raw_len) in priced {
            if seen.insert(chunk.hash) {
                if frame.is_none() {
                    incompressible.insert(chunk.hash);
                }
                reuses |= frame == Some(0);
                new_bytes = add(new_bytes, frame.unwrap_or(raw_len))?;
            }
            chunks.push(chunk);
        }
        if new_bytes > limit {
            return Ok(None);
        }
    }
    let layout = Layout::raw_cdc(content_hash, bytes.len() as u64, chunks.clone());
    layout.validate()?;
    new_bytes = add(new_bytes, serialize_canonical(&layout)?.1.len() as u64)?;
    Ok((new_bytes <= limit).then_some(Priced {
        layout,
        chunks,
        incompressible,
        new_bytes,
        reuses,
    }))
}

/// The highest ordinary cost at which a structured plan is still refused.
///
/// A plan that `starts_history` may cost up to one percent more than ordinary storage, because
/// later saves can reuse its chunks. Any other plan must be strictly cheaper.
pub(super) fn refusal_limit(new_bytes: u64, starts_history: bool) -> u64 {
    if !starts_history {
        return new_bytes;
    }
    let scaled = u128::from(new_bytes) * 100;
    (scaled.div_ceil(101) as u64).saturating_sub(1)
}

fn add(total: u64, more: u64) -> Result<u64> {
    total
        .checked_add(more)
        .ok_or_else(|| TalosError::MeshCodec("storage plan cost overflow".into()))
}

impl Priced {
    /// Store the priced chunks, then prove that they restore the exact input.
    pub(super) fn persist(self, store: &FsChunkStore, bytes: &[u8]) -> Result<Layout> {
        let mut seen = HashSet::new();
        let distinct: Vec<_> = self
            .chunks
            .iter()
            .filter(|chunk| seen.insert(chunk.hash))
            .collect();
        for batch in distinct.chunks(batch_len()) {
            batch.par_iter().try_for_each(|chunk| -> Result<()> {
                let raw = &bytes[chunk.offset as usize..][..chunk.size as usize];
                if self.incompressible.contains(&chunk.hash) {
                    return store.put_incompressible(&chunk.hash, raw);
                }
                if store.put(raw)?.hash != chunk.hash {
                    return Err(TalosError::InvalidOperation(
                        "file changed while it was being stored".into(),
                    ));
                }
                Ok(())
            })?;
        }
        decode_raw_to(&self.layout, &self.chunks, store, &mut std::io::sink())?;
        Ok(self.layout)
    }
}
