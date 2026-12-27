use std::collections::{btree_map::Entry, BTreeMap};
use std::sync::Mutex;

use crate::cas::chunker::chunk_iter;
use crate::cas::polymesh_delta::decode_raw_to;
use crate::cas::store::{compressed_frame_len, raw_frame_len};
use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSink, ChunkSource, FsChunkStore, Hash, Layout,
    SINGLE_CHUNK_THRESHOLD,
};
use crate::error::{Result, TalosError};
use crate::mesh::stl::detect_binary_stl_count;
use crate::mesh::{decode_layout, encode_file, EncodeOutcome, FallbackReason, MeshCodecConfig};
use crate::objects::ArtifactKind;

#[derive(Clone, Copy)]
pub(super) struct CaptureLimits {
    pub bytes: usize,
    pub chunks: usize,
}

pub(super) const CAPTURE_LIMITS: CaptureLimits = CaptureLimits {
    bytes: 128 * 1024 * 1024,
    chunks: 131_072,
};

pub(super) fn eligible(bytes: &[u8], config: &MeshCodecConfig) -> bool {
    config.enabled
        && bytes.len() <= config.max_bytes
        && (!config.enforce_min_size || bytes.len() > SINGLE_CHUNK_THRESHOLD)
        && detect_binary_stl_count(bytes).is_some_and(|count| count != 0)
}

#[derive(Default)]
struct Capture {
    chunks: BTreeMap<Hash, Vec<u8>>,
    bytes: usize,
    exceeded: bool,
}

struct Candidate<'a> {
    source: &'a FsChunkStore,
    limits: CaptureLimits,
    capture: Mutex<Capture>,
}

impl ChunkSink for Candidate<'_> {
    fn put(&self, bytes: &[u8]) -> Result<ChunkRef> {
        let hash = Hash::of_bytes(bytes);
        let mut capture = self.capture.lock().expect("STL candidate lock poisoned");
        let Capture {
            chunks,
            bytes: used,
            exceeded,
        } = &mut *capture;
        if !*exceeded {
            let count = chunks.len();
            if let Entry::Vacant(entry) = chunks.entry(hash) {
                if bytes.len() > self.limits.bytes - *used || count == self.limits.chunks {
                    chunks.clear();
                    *exceeded = true;
                } else {
                    entry.insert(bytes.to_vec());
                    *used += bytes.len();
                }
            }
        }
        Ok(ChunkRef {
            hash,
            offset: 0,
            size: bytes.len() as u64,
        })
    }
}

impl ChunkSource for Candidate<'_> {
    fn gpu_preference(&self) -> Option<bool> {
        self.source.gpu_preference()
    }

    fn gpu_backend(&self) -> crate::repo::config::GpuBackend {
        self.source.gpu_backend()
    }

    fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
        self.capture
            .lock()
            .expect("STL candidate lock poisoned")
            .chunks
            .get(hash)
            .cloned()
            .ok_or_else(|| TalosError::ChunkNotFound(hash.to_hex()))
    }

    fn exists(&self, hash: &Hash) -> bool {
        self.capture
            .lock()
            .expect("STL candidate lock poisoned")
            .chunks
            .contains_key(hash)
    }
}

pub(super) fn encode(
    path: &str,
    kind: ArtifactKind,
    bytes: &[u8],
    config: &MeshCodecConfig,
    store: &FsChunkStore,
    limits: CaptureLimits,
) -> Result<EncodeOutcome> {
    let candidate = Candidate {
        source: store,
        limits,
        capture: Mutex::default(),
    };
    let mut config = config.clone();
    config.enforce_size_gate = false;
    let mut outcome = encode_file(path, kind, bytes, &config, &candidate)?;
    let capture = candidate
        .capture
        .into_inner()
        .expect("STL candidate lock poisoned");
    if outcome.fallback_reason.is_none() && !capture.exceeded {
        outcome.layout.validate()?;
        let mut cost = serialize_canonical(&outcome.layout)?.1.len() as u64;
        for (hash, chunk) in &capture.chunks {
            if !store.exists(hash) {
                cost += compressed_frame_len(chunk).unwrap_or_else(|| raw_frame_len(chunk));
            }
        }
        let raw = super::cost::price(
            store,
            outcome.layout.content_hash,
            bytes,
            chunk_iter(bytes),
            cost,
        )?;
        if let Some(raw) = raw {
            outcome.layout = raw.persist(store, bytes)?;
            outcome.fallback_reason = Some(FallbackReason::NoSizeGain);
            return Ok(outcome);
        }
        for (hash, chunk) in capture.chunks {
            if store.put(&chunk)?.hash != hash {
                return Err(TalosError::InvalidOperation(
                    "STL candidate changed during storage".into(),
                ));
            }
        }
        decode_layout(&outcome.layout, store)?;
        return Ok(outcome);
    }
    if outcome.fallback_reason.is_none() {
        outcome.fallback_reason = Some(FallbackReason::CandidateLimit);
    }
    drop(capture);
    let chunks = store.put_stream(bytes)?;
    outcome.layout = Layout::raw_cdc(
        outcome.layout.content_hash,
        bytes.len() as u64,
        chunks.clone(),
    );
    decode_raw_to(&outcome.layout, &chunks, store, &mut std::io::sink())?;
    Ok(outcome)
}
