//! Side-effect-free deduplicated chunk and layout cost pricing for grouped polyMesh storage plans.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::cas::chunker::chunk_iter;
use crate::cas::store::{compressed_frame_len, raw_frame_len};
#[cfg(test)]
use crate::cas::ChunkSlice;
use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSink, ChunkSource, FsChunkStore, Hash, Layout,
};
use crate::error::{Result, TalosError};

/// Pre-chunked stream cost data computed without mutating CAS storage.
#[derive(Debug, Clone)]
pub(crate) struct PricedStream {
    pub refs: Vec<ChunkRef>,
    pub missing_framed_bytes: HashMap<Hash, (u64, bool)>,
    pub existing_framed_bytes: HashMap<Hash, u64>,
}

impl PricedStream {
    pub(crate) fn analyze(store: &FsChunkStore, bytes: &[u8]) -> Result<Self> {
        let mut refs = Vec::new();
        let mut missing_framed_bytes = HashMap::new();
        let mut existing_framed_bytes = HashMap::new();
        for slice in chunk_iter(bytes) {
            let raw = &bytes[slice.offset..slice.offset + slice.length];
            let hash = Hash::of_bytes(raw);
            if !missing_framed_bytes.contains_key(&hash)
                && !existing_framed_bytes.contains_key(&hash)
            {
                if store.exists(&hash) {
                    existing_framed_bytes.insert(hash, store.disk_size(&hash)?);
                } else {
                    let (len, incompressible) = match compressed_frame_len(raw) {
                        Some(n) => (n, false),
                        None => (raw_frame_len(raw), true),
                    };
                    missing_framed_bytes.insert(hash, (len, incompressible));
                }
            }
            refs.push(ChunkRef {
                hash,
                offset: slice.offset as u64,
                size: slice.length as u64,
            });
        }
        Ok(Self {
            refs,
            missing_framed_bytes,
            existing_framed_bytes,
        })
    }
}

/// Strategy choice evaluated for a group of changed polyMesh outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanChoice {
    AllRaw,
    PointsDeltaRawTopology,
    RawPointsTopologyDelta,
    BothDeltas,
}

/// Priced candidate storage plan with zero CAS side effects until explicitly persisted.
#[derive(Debug, Clone)]
pub(crate) struct EvaluatedPlan {
    pub choice: PlanChoice,
    pub new_cost_bytes: u64,
    pub retained_dependency_bytes: u64,
    pub reused_count: usize,
    pub dependency_count: usize,
    pub raw_member_count: usize,
    pub descriptor_digest: Hash,
    pub layouts: Vec<(String, Layout)>,
    pub write_points_patch: bool,
    pub write_topology_patch: bool,
}

/// Flags selecting which encoded patch streams a candidate storage plan writes.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PatchWrites {
    pub points: bool,
    pub topology: bool,
}

/// Evaluate exact deduplicated storage cost and tie-break metrics for one whole-group plan.
pub(crate) fn evaluate_plan(
    store: &FsChunkStore,
    choice: PlanChoice,
    layouts: Vec<(String, Layout)>,
    priced_sources: &[&PricedStream],
    reused_count: usize,
    raw_member_count: usize,
    writes: PatchWrites,
) -> Result<EvaluatedPlan> {
    let mut missing_map: HashMap<Hash, u64> = HashMap::new();
    let mut existing_map: HashMap<Hash, u64> = HashMap::new();
    for source in priced_sources {
        for (&hash, &(len, _)) in &source.missing_framed_bytes {
            missing_map.entry(hash).or_insert(len);
        }
        for (&hash, &len) in &source.existing_framed_bytes {
            existing_map.entry(hash).or_insert(len);
        }
    }

    let mut required_chunks = HashSet::new();
    let mut new_cost_bytes = 0u64;
    let mut descriptor_keys = BTreeMap::new();
    for (rel, layout) in &layouts {
        let (layout_id, encoded) = serialize_canonical(layout)?;
        new_cost_bytes = new_cost_bytes
            .checked_add(encoded.len() as u64)
            .ok_or_else(|| TalosError::MeshCodec("plan layout cost overflow".into()))?;
        descriptor_keys.insert(rel.as_str(), layout_id);
        for chunk in layout.referenced_chunks() {
            required_chunks.insert(chunk);
        }
    }

    let mut retained_dependency_bytes = 0u64;
    for chunk in &required_chunks {
        if let Some(&len) = missing_map.get(chunk) {
            new_cost_bytes = new_cost_bytes
                .checked_add(len)
                .ok_or_else(|| TalosError::MeshCodec("plan chunk cost overflow".into()))?;
            retained_dependency_bytes = retained_dependency_bytes
                .checked_add(len)
                .ok_or_else(|| TalosError::MeshCodec("plan dependency bytes overflow".into()))?;
        } else if let Some(&len) = existing_map.get(chunk) {
            retained_dependency_bytes = retained_dependency_bytes
                .checked_add(len)
                .ok_or_else(|| TalosError::MeshCodec("plan dependency bytes overflow".into()))?;
        } else {
            let len = store.disk_size(chunk)?;
            retained_dependency_bytes = retained_dependency_bytes
                .checked_add(len)
                .ok_or_else(|| TalosError::MeshCodec("plan dependency bytes overflow".into()))?;
        }
    }

    let (descriptor_digest, _) = serialize_canonical(&descriptor_keys)?;
    Ok(EvaluatedPlan {
        choice,
        new_cost_bytes,
        retained_dependency_bytes,
        reused_count,
        dependency_count: required_chunks.len(),
        raw_member_count,
        descriptor_digest,
        layouts,
        write_points_patch: writes.points,
        write_topology_patch: writes.topology,
    })
}

/// Select the winning plan: delta must strictly beat `all_raw`; ties break deterministically.
pub(crate) fn select_winning_plan(
    all_raw: EvaluatedPlan,
    delta_plans: Vec<EvaluatedPlan>,
) -> EvaluatedPlan {
    let mut best_delta: Option<EvaluatedPlan> = None;
    for candidate in delta_plans {
        if candidate.new_cost_bytes >= all_raw.new_cost_bytes {
            continue;
        }
        let better = match &best_delta {
            None => true,
            Some(current) => compare_plans(&candidate, current).is_lt(),
        };
        if better {
            best_delta = Some(candidate);
        }
    }
    best_delta.unwrap_or(all_raw)
}

fn compare_plans(a: &EvaluatedPlan, b: &EvaluatedPlan) -> std::cmp::Ordering {
    a.new_cost_bytes
        .cmp(&b.new_cost_bytes)
        .then_with(|| b.reused_count.cmp(&a.reused_count))
        .then_with(|| a.dependency_count.cmp(&b.dependency_count))
        .then_with(|| b.raw_member_count.cmp(&a.raw_member_count))
        .then_with(|| a.descriptor_digest.cmp(&b.descriptor_digest))
}

/// Persist all missing chunks of a priced patch buffer, verifying any already-present chunks.
pub(crate) fn persist_priced_stream(
    store: &FsChunkStore,
    bytes: &[u8],
    priced: &PricedStream,
) -> Result<()> {
    let mut persisted = HashSet::new();
    for chunk in &priced.refs {
        if !persisted.insert(chunk.hash) {
            continue;
        }
        let start = chunk.offset as usize;
        let end = start + chunk.size as usize;
        if store.exists(&chunk.hash) {
            store.get(&chunk.hash)?;
        } else if priced
            .missing_framed_bytes
            .get(&chunk.hash)
            .is_some_and(|&(_, incompressible)| incompressible)
        {
            store.put_incompressible(&chunk.hash, &bytes[start..end])?;
        } else {
            store.put(&bytes[start..end])?;
        }
    }
    Ok(())
}

/// Incremental unique framed-byte and canonical layout cost estimator.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct CdcCost {
    pub bytes: u64,
    pub seen: HashSet<Hash>,
    pub incompressible: HashSet<Hash>,
}

#[cfg(test)]
impl CdcCost {
    pub(crate) fn raw_exceeds(
        &mut self,
        store: &FsChunkStore,
        content_hash: Hash,
        bytes: &[u8],
        limit: u64,
    ) -> Result<bool> {
        let mut refs = Vec::new();
        for slice in chunk_iter(bytes) {
            refs.push(self.add_chunk(store, bytes, slice)?);
            if self.bytes > limit {
                return Ok(true);
            }
        }
        self.add_layout(&Layout::raw_cdc(content_hash, bytes.len() as u64, refs))?;
        Ok(self.bytes > limit)
    }

    fn add_chunk(
        &mut self,
        store: &FsChunkStore,
        bytes: &[u8],
        slice: ChunkSlice,
    ) -> Result<ChunkRef> {
        let raw = &bytes[slice.offset..slice.offset + slice.length];
        let hash = Hash::of_bytes(raw);
        if self.seen.insert(hash) && !store.exists(&hash) {
            let add = compressed_frame_len(raw).unwrap_or_else(|| {
                self.incompressible.insert(hash);
                raw_frame_len(raw)
            });
            self.bytes = self
                .bytes
                .checked_add(add)
                .ok_or_else(|| TalosError::MeshCodec("cost overflow".into()))?;
        }
        Ok(ChunkRef {
            hash,
            offset: slice.offset as u64,
            size: slice.length as u64,
        })
    }

    fn add_layout(&mut self, layout: &Layout) -> Result<()> {
        let (_, encoded) = serialize_canonical(layout)?;
        self.bytes = self
            .bytes
            .checked_add(encoded.len() as u64)
            .ok_or_else(|| TalosError::MeshCodec("layout cost overflow".into()))?;
        Ok(())
    }
}
