//! Metadata of the `adaptive-streams-v1` layout.

use serde::{Deserialize, Serialize};

use super::{ChunkRef, Hash, Layout, LayoutBody, CDC_MAX_SIZE};
use crate::error::Result;
use crate::streams::{bad, MAX_FRAMING_BYTES, MAX_RECIPE_BYTES};

/// Streams partition the flat chunk list in order; offsets restart at zero in each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredStream {
    pub chunk_count: u32,
    pub size: u64,
}

/// Chunk lists of a validated `adaptive-streams-v1` layout.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AdaptiveStreams<'a> {
    pub recipe: &'a [ChunkRef],
    pub framing: &'a [ChunkRef],
    pub framing_size: u64,
    pub content: &'a [ChunkRef],
    pub content_size: u64,
}

impl Layout {
    pub(crate) fn adaptive_streams_v1(
        content_hash: Hash,
        size_bytes: u64,
        [recipe, framing, content]: [Vec<ChunkRef>; 3],
    ) -> Result<Self> {
        let describe = |chunks: &[ChunkRef]| -> Result<StoredStream> {
            Ok(StoredStream {
                chunk_count: u32::try_from(chunks.len()).map_err(|_| bad("too many chunks"))?,
                size: chunks.last().map_or(0, |last| last.offset + last.size),
            })
        };
        let layout = Self {
            obj_type: "layout".into(),
            schema_version: 1,
            content_hash,
            size_bytes,
            body: LayoutBody::AdaptiveStreamsV1 {
                recipe: describe(&recipe)?,
                framing: describe(&framing)?,
                content: describe(&content)?,
                chunks: [recipe, framing, content].concat(),
            },
        };
        layout.split_adaptive_streams()?;
        Ok(layout)
    }

    /// Check every count, range and size before any of them is trusted.
    pub(crate) fn split_adaptive_streams(&self) -> Result<AdaptiveStreams<'_>> {
        let LayoutBody::AdaptiveStreamsV1 {
            recipe,
            framing,
            content,
            chunks,
        } = &self.body
        else {
            return Err(bad("unexpected encoding"));
        };
        if self.obj_type != "layout" || self.schema_version != 1 || self.size_bytes == 0 {
            return Err(bad("header"));
        }
        if !(1..=MAX_RECIPE_BYTES).contains(&recipe.size) || framing.size > MAX_FRAMING_BYTES {
            return Err(bad("recipe or framing size"));
        }
        let mut rest = chunks.as_slice();
        let mut take = |stream: &StoredStream| {
            let count = stream.chunk_count as usize;
            if count > rest.len() {
                return Err(bad("chunk count"));
            }
            let (chunks, tail) = rest.split_at(count);
            rest = tail;
            check_ranges(stream.size, chunks).map(|()| chunks)
        };
        let parts = AdaptiveStreams {
            recipe: take(recipe)?,
            framing: take(framing)?,
            framing_size: framing.size,
            content: take(content)?,
            content_size: content.size,
        };
        if !rest.is_empty() {
            return Err(bad("unassigned chunks"));
        }
        Ok(parts)
    }
}

fn check_ranges(size: u64, chunks: &[ChunkRef]) -> Result<()> {
    let mut offset = 0u64;
    for chunk in chunks {
        if chunk.offset != offset || chunk.size == 0 || chunk.size > u64::from(CDC_MAX_SIZE) {
            return Err(bad("chunk range"));
        }
        offset = offset
            .checked_add(chunk.size)
            .ok_or_else(|| bad("chunk range overflow"))?;
    }
    if offset != size {
        return Err(bad("stream size"));
    }
    Ok(())
}
