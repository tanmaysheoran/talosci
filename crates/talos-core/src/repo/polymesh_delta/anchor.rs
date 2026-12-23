//! Coherent raw-stream anchor resolution for flat consecutive `polymesh-delta-v1` layouts.

use std::collections::{BTreeMap, BTreeSet};

use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSource, Hash, LayoutBody, PolyMeshRole, PolyMeshStream,
};
use crate::error::{Result, TalosError};
use crate::objects::TreeEntry;
use crate::repo::{Promises, TalosRepo};

pub(crate) const MAX_TOPOLOGY_ENCODES: usize = 1;

/// One validated raw byte stream backed directly by CAS chunk references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawStreamRef {
    pub stream: PolyMeshStream,
    pub chunks: Vec<ChunkRef>,
}

/// Origin classification for a coherent five-stream topology anchor tuple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnchorOrigin {
    CompleteRawHead,
    EmbeddedTuple { shared_roles: usize },
}

/// Coherent ordered five-stream base tuple (`points, faces, owner, neighbour, boundary`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnchorTuple {
    pub streams: [RawStreamRef; 5],
    pub physical_key: Hash,
    pub origin: AnchorOrigin,
}

/// Result of looking up a single raw points base stream.
#[derive(Debug)]
pub(crate) enum PointsAnchorOutcome {
    Found {
        stream: RawStreamRef,
        physical_key: Hash,
    },
    Deferred,
    Unavailable,
}

/// Result of resolving ordered coherent five-stream topology anchor candidates.
#[derive(Debug)]
pub(crate) struct TopologyAnchorOutcome {
    pub candidates: Vec<AnchorTuple>,
    pub skipped_alternatives: usize,
    pub deferred_seen: bool,
}

pub(crate) fn stream_meta(size: u64, hash: Hash, chunks: &[ChunkRef]) -> Result<PolyMeshStream> {
    Ok(PolyMeshStream {
        size,
        hash,
        chunk_count: u32::try_from(chunks.len())
            .map_err(|_| TalosError::MeshCodec("too many polyMesh chunks".into()))?,
    })
}

pub(crate) fn physical_plan_key(streams: &[RawStreamRef]) -> Result<Hash> {
    let payload: Vec<(&PolyMeshStream, &[ChunkRef])> = streams
        .iter()
        .map(|s| (&s.stream, s.chunks.as_slice()))
        .collect();
    let (digest, _) = serialize_canonical(&payload)?;
    Ok(digest)
}

enum ChunkAvailability {
    Present,
    Deferred,
}

fn verify_stream_chunks(
    repo: &TalosRepo,
    chunks: &[ChunkRef],
    promises: &Promises,
) -> Result<ChunkAvailability> {
    for chunk in chunks {
        if repo.chunks().exists(&chunk.hash) {
            continue;
        }
        if promises.chunks.contains(&chunk.hash) {
            return Ok(ChunkAvailability::Deferred);
        }
        return Err(TalosError::ChunkNotFound(chunk.hash.to_hex()));
    }
    Ok(ChunkAvailability::Present)
}

fn extract_raw_stream(repo: &TalosRepo, entry: &TreeEntry) -> Result<Option<RawStreamRef>> {
    let art = repo.get_artifact(&entry.artifact_id)?;
    let layout = repo.load_layout(&art.content_hash)?;
    if layout.size_bytes != art.size_bytes {
        return Err(TalosError::InvalidOperation(format!(
            "layout size mismatch for artifact {}",
            entry.artifact_id
        )));
    }
    match &layout.body {
        LayoutBody::RawCdc { .. } => {
            let chunks = layout.validate_raw_cdc_stream()?.to_vec();
            let stream = stream_meta(layout.size_bytes, layout.content_hash, &chunks)?;
            Ok(Some(RawStreamRef { stream, chunks }))
        }
        _ => Ok(None),
    }
}

/// Resolve a coherent raw points stream from HEAD's points layout (raw or flat v1 delta).
pub(crate) fn resolve_points_anchor(
    repo: &TalosRepo,
    head_points: &TreeEntry,
    promises: &Promises,
) -> Result<PointsAnchorOutcome> {
    let art = repo.get_artifact(&head_points.artifact_id)?;
    let layout = repo.load_layout(&art.content_hash)?;
    if layout.size_bytes != art.size_bytes {
        return Err(TalosError::InvalidOperation(format!(
            "points layout size mismatch for {}",
            head_points.path
        )));
    }
    let raw_ref = match &layout.body {
        LayoutBody::RawCdc { .. } => {
            let chunks = layout.validate_raw_cdc_stream()?.to_vec();
            let stream = stream_meta(layout.size_bytes, layout.content_hash, &chunks)?;
            RawStreamRef { stream, chunks }
        }
        LayoutBody::PolyMeshDeltaV1 { .. } => {
            let split = layout.split_polymesh_v1()?;
            if split.role != PolyMeshRole::Points || split.bases.len() != 1 {
                return Ok(PointsAnchorOutcome::Unavailable);
            }
            let (stream, chunks) = split.bases.into_iter().next().unwrap();
            RawStreamRef { stream, chunks }
        }
        _ => return Ok(PointsAnchorOutcome::Unavailable),
    };
    match verify_stream_chunks(repo, &raw_ref.chunks, promises)? {
        ChunkAvailability::Present => {
            let physical_key = physical_plan_key(std::slice::from_ref(&raw_ref))?;
            Ok(PointsAnchorOutcome::Found {
                stream: raw_ref,
                physical_key,
            })
        }
        ChunkAvailability::Deferred => Ok(PointsAnchorOutcome::Deferred),
    }
}

/// Resolve ordered coherent five-stream topology anchor tuples from a parent tree inventory.
pub(crate) fn resolve_topology_anchors(
    repo: &TalosRepo,
    members: &[String; 5],
    parent_entries: &BTreeMap<String, TreeEntry>,
    promises: &Promises,
    budget: usize,
) -> Result<TopologyAnchorOutcome> {
    let mut head_entries = Vec::with_capacity(5);
    for rel in members {
        let Some(entry) = parent_entries.get(rel) else {
            return Ok(TopologyAnchorOutcome {
                candidates: Vec::new(),
                skipped_alternatives: 0,
                deferred_seen: false,
            });
        };
        head_entries.push(entry);
    }

    let mut deferred_seen = false;
    let mut raw_streams = Vec::with_capacity(5);
    let mut all_raw = true;
    for entry in &head_entries {
        match extract_raw_stream(repo, entry)? {
            Some(stream_ref) => raw_streams.push(stream_ref),
            None => {
                all_raw = false;
                break;
            }
        }
    }

    let mut candidates = Vec::new();
    let mut seen_keys = BTreeSet::new();

    if all_raw && raw_streams.len() == 5 {
        let arr: [RawStreamRef; 5] = raw_streams.try_into().unwrap();
        let mut all_present = true;
        for s in &arr {
            if matches!(
                verify_stream_chunks(repo, &s.chunks, promises)?,
                ChunkAvailability::Deferred
            ) {
                deferred_seen = true;
                all_present = false;
                break;
            }
        }
        if all_present {
            let key = physical_plan_key(&arr)?;
            seen_keys.insert(key);
            candidates.push(AnchorTuple {
                streams: arr,
                physical_key: key,
                origin: AnchorOrigin::CompleteRawHead,
            });
        }
    }

    let topo_roles = [
        (1usize, PolyMeshRole::Faces),
        (2usize, PolyMeshRole::Owner),
        (3usize, PolyMeshRole::Neighbour),
    ];
    let mut embedded: BTreeMap<Hash, ([RawStreamRef; 5], usize)> = BTreeMap::new();
    for (idx, expected_role) in topo_roles {
        let entry = head_entries[idx];
        let art = repo.get_artifact(&entry.artifact_id)?;
        let layout = repo.load_layout(&art.content_hash)?;
        if layout.size_bytes != art.size_bytes {
            return Err(TalosError::InvalidOperation(format!(
                "topology layout size mismatch for {}",
                entry.path
            )));
        }
        if !matches!(layout.body, LayoutBody::PolyMeshDeltaV1 { .. }) {
            continue;
        }
        let split = layout.split_polymesh_v1()?;
        if split.role != expected_role || split.bases.len() != 5 {
            return Err(TalosError::MeshCodec(format!(
                "invalid embedded topology role for {}",
                entry.path
            )));
        }
        let refs: Vec<RawStreamRef> = split
            .bases
            .into_iter()
            .map(|(stream, chunks)| RawStreamRef { stream, chunks })
            .collect();
        let arr: [RawStreamRef; 5] = refs.try_into().unwrap();
        let key = physical_plan_key(&arr)?;
        if seen_keys.contains(&key) {
            continue;
        }
        let mut all_present = true;
        for s in &arr {
            if matches!(
                verify_stream_chunks(repo, &s.chunks, promises)?,
                ChunkAvailability::Deferred
            ) {
                deferred_seen = true;
                all_present = false;
                break;
            }
        }
        if all_present {
            embedded
                .entry(key)
                .and_modify(|(_, count)| *count += 1)
                .or_insert((arr, 1));
        }
    }

    let mut embedded_list: Vec<AnchorTuple> = embedded
        .into_iter()
        .map(|(key, (streams, shared_roles))| AnchorTuple {
            streams,
            physical_key: key,
            origin: AnchorOrigin::EmbeddedTuple { shared_roles },
        })
        .collect();
    embedded_list.sort_by(|a, b| {
        let count_a = match a.origin {
            AnchorOrigin::EmbeddedTuple { shared_roles } => shared_roles,
            _ => 0,
        };
        let count_b = match b.origin {
            AnchorOrigin::EmbeddedTuple { shared_roles } => shared_roles,
            _ => 0,
        };
        count_b
            .cmp(&count_a)
            .then_with(|| a.physical_key.cmp(&b.physical_key))
    });
    candidates.extend(embedded_list);

    let limit = budget.max(1);
    let skipped_alternatives = candidates.len().saturating_sub(limit);
    candidates.truncate(limit);
    Ok(TopologyAnchorOutcome {
        candidates,
        skipped_alternatives,
        deferred_seen,
    })
}

/// Resolve bounded points anchor candidates across multiple parent trees (for synthetic merges).
pub(crate) fn resolve_multi_parent_points_anchors(
    repo: &TalosRepo,
    points_rel: &str,
    parents: &[BTreeMap<String, TreeEntry>],
    promises: &Promises,
) -> Result<Vec<(RawStreamRef, Hash, usize)>> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (idx, tree) in parents.iter().enumerate() {
        let Some(entry) = tree.get(points_rel) else {
            continue;
        };
        if let PointsAnchorOutcome::Found {
            stream,
            physical_key,
        } = resolve_points_anchor(repo, entry, promises)?
        {
            if seen.insert(physical_key) {
                out.push((stream, physical_key, idx));
            }
        }
    }
    Ok(out)
}
