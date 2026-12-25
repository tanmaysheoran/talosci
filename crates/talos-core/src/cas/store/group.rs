//! Store many chunks with shared directory barriers.

use std::collections::HashSet;

use rayon::prelude::*;

use super::{encode_chunk_frame, verify_frame, FsChunkStore};
use crate::cas::durability::{checkpoint, entry_present, Event};
use crate::cas::hash::Hash;
use crate::error::Result;

/// Raw bytes that a group holds on average, and the most chunks in one.
const GROUP_BYTES: usize = 64 * 1024 * 1024;
const GROUP_CHUNKS: usize = 512;

/// A chunk's bytes, either as they are or already framed.
pub(crate) enum Payload {
    Raw(Vec<u8>),
    Framed(Vec<u8>),
}

impl FsChunkStore {
    /// Store every item under the hash that `load` returns for it, and return the hashes in order.
    /// `load` vouches that the hash names those bytes. `average` is the expected chunk size.
    pub(crate) fn put_all<T: Sync>(
        &self,
        items: &[T],
        average: usize,
        load: impl Fn(&T) -> Result<(Hash, Payload)> + Sync,
    ) -> Result<Vec<Hash>> {
        let mut hashes = Vec::with_capacity(items.len());
        let mut seen = HashSet::new();
        for group in items.chunks((GROUP_BYTES / average.max(1)).clamp(1, GROUP_CHUNKS)) {
            let framed = group
                .par_iter()
                .map(|item| {
                    let (hash, payload) = load(item)?;
                    let path = self.chunk_path(&hash);
                    let framed = (!entry_present(&path)?).then(|| match payload {
                        Payload::Raw(bytes) => encode_chunk_frame(&bytes),
                        Payload::Framed(framed) => framed,
                    });
                    Ok((hash, path, framed))
                })
                .collect::<Result<Vec<_>>>()?;
            let mut names = Vec::with_capacity(framed.len());
            let mut members = Vec::with_capacity(framed.len());
            for (hash, path, framed) in framed {
                hashes.push(hash);
                if seen.insert(hash) {
                    names.push(hash);
                    members.push((path, framed));
                }
            }
            self.root
                .put_batch(&members, |at, framed| verify_frame(framed, &names[at]))?;
            for (path, _) in &members {
                checkpoint(Event::ChunkStored, path)?;
            }
        }
        Ok(hashes)
    }
}
