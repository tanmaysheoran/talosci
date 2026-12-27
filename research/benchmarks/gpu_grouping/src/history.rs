use std::collections::HashMap;
use std::time::Instant;

use serde_json::{json, Value};
use talos_core::cas::{chunk_ranges, Hash};
use talos_core::mesh::stl::detect_binary_stl_count;

use crate::codec::compress_chunk;

#[derive(PartialEq)]
enum Frame {
    Raw(Vec<u8>),
    Zstd(Vec<u8>),
}

impl Frame {
    fn new(raw: &[u8]) -> Self {
        match compress_chunk(raw) {
            Some(data) => Self::Zstd(data),
            None => Self::Raw(raw.to_vec()),
        }
    }

    fn size(&self) -> usize {
        match self {
            Self::Raw(data) | Self::Zstd(data) => data.len() + 1,
        }
    }
}

#[derive(Default)]
pub struct History {
    stored: HashMap<Hash, Frame>,
}

#[derive(PartialEq)]
pub struct Revision {
    ordered: Vec<Hash>,
    added: HashMap<Hash, Frame>,
}

impl History {
    pub fn stage(&self, chunks: &[Vec<u8>]) -> Revision {
        let mut added = HashMap::new();
        let mut ordered = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let hash = Hash::of_bytes(chunk);
            ordered.push(hash);
            if !self.stored.contains_key(&hash) {
                added.entry(hash).or_insert_with(|| Frame::new(chunk));
            }
        }
        Revision { ordered, added }
    }

    pub fn frames(&self, revision: &Revision, chunks: &[Vec<u8>]) -> Vec<Option<Vec<u8>>> {
        assert_eq!(revision.ordered.len(), chunks.len());
        revision
            .ordered
            .iter()
            .zip(chunks)
            .map(|(hash, chunk)| {
                let frame = self
                    .stored
                    .get(hash)
                    .unwrap_or_else(|| &revision.added[hash]);
                match frame {
                    Frame::Raw(data) => {
                        assert!(data == chunk);
                        None
                    }
                    Frame::Zstd(data) => Some(data.clone()),
                }
            })
            .collect()
    }

    pub fn advance(&mut self, revision: Revision, cells: usize) -> Value {
        let reused_cells = revision.ordered[1..=cells]
            .iter()
            .filter(|hash| self.stored.contains_key(hash))
            .count();
        let added_bytes: usize = revision.added.values().map(Frame::size).sum();
        let added_chunks = revision.added.len();
        self.stored.extend(revision.added);
        let stored_bytes: usize = self.stored.values().map(Frame::size).sum();
        json!({
            "occurrences": revision.ordered.len(), "added_chunks": added_chunks,
            "added_bytes": added_bytes, "stored_bytes": stored_bytes,
            "stored_chunks": self.stored.len(), "reused_cells": reused_cells,
        })
    }
}

pub fn raw_control(raw: &[u8]) -> Value {
    assert!(detect_binary_stl_count(raw).is_none());
    let store = History::default();
    let mut trials = Vec::new();
    let mut size = None;
    for _ in 0..7 {
        let start = Instant::now();
        let chunks: Vec<_> = chunk_ranges(raw)
            .into_iter()
            .map(|r| raw[r.offset..r.offset + r.length].to_vec())
            .collect();
        let revision = store.stage(&chunks);
        trials.push(start.elapsed().as_secs_f64() * 1e3);
        let mut restored = Vec::new();
        for hash in &revision.ordered {
            let chunk = match &revision.added[hash] {
                Frame::Raw(bytes) => bytes.clone(),
                Frame::Zstd(bytes) => zstd::bulk::decompress(bytes, raw.len()).unwrap(),
            };
            assert_eq!(Hash::of_bytes(&chunk), *hash);
            restored.extend(chunk);
        }
        assert!(raw == restored);
        let bytes: usize = revision.added.values().map(Frame::size).sum();
        assert_eq!(*size.get_or_insert(bytes), bytes);
    }
    json!({
        "input_bytes": raw.len(), "input_blake3": Hash::of_bytes(raw),
        "encoding": "raw-cdc", "frame_bytes": size.unwrap(),
        "verified_trials": trials.len(), "total_ms": trials,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::compress;

    #[test]
    fn non_binary_source_uses_raw_chunks() {
        let control = raw_control(&b"facet normal 1 0 0\n".repeat(2048));
        assert_eq!(control["encoding"], "raw-cdc");
        assert_eq!(control["verified_trials"], 7);
        assert!(control["frame_bytes"].as_u64().unwrap() < 2048);
    }

    #[test]
    fn repeats_do_not_prime_other_trials_or_charge_a_revert() {
        let mut history = History::default();
        let base = vec![vec![1, 2], vec![3; 1024], vec![3; 1024]];
        let initial = history.stage(&base);
        assert!(history.stage(&base) == initial);
        assert_eq!(history.frames(&initial, &base), compress(&base));
        let first = history.advance(initial, 2);
        assert_eq!(first["added_chunks"], 2);
        assert_eq!(first["reused_cells"], 0);
        assert_eq!(
            first["added_bytes"],
            4 + compress_chunk(&base[1]).unwrap().len()
        );
        let mut edit = base.clone();
        edit[1] = vec![9, 8, 7];
        let next = history.advance(history.stage(&edit), 2);
        assert_eq!(next["added_bytes"], 4);
        assert_eq!(next["reused_cells"], 1);
        let revert = history.stage(&base);
        assert_eq!(history.frames(&revert, &base), compress(&base));
        let last = history.advance(revert, 2);
        assert_eq!(last["added_bytes"], 0);
        assert_eq!(last["stored_bytes"], next["stored_bytes"]);
        assert_eq!(last["reused_cells"], 2);
    }
}
