//! Opt-in directory prepass for `TalosRepo::add`. It prepares storage layouts only;
//! each selected path still goes through normal artifact creation and staging.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::path::Path;

use memmap2::Mmap;

use super::{hash_file, matches_working_stat, AddOptions, IgnoreMatcher, TalosRepo, TreeEntry};
use crate::cas::layout::validate_polymesh_chunks;
use crate::cas::polymesh_delta::write_stream;
use crate::cas::store::{compressed_frame_len, raw_frame_len};
use crate::cas::{
    chunker::chunk_iter, serialize_canonical, ChunkRef, ChunkSink, ChunkSlice, ChunkSource,
    FsChunkStore, Hash, Layout, LayoutBody, PolyMeshRole, PolyMeshStream,
};
use crate::error::{Result, TalosError};
use crate::polymesh::profile::Timer;
use crate::polymesh::{encode_with_gpu, points, verify_topology};

struct Input {
    rel: String,
    base: PolyMeshStream,
    chunks: Vec<ChunkRef>,
    target_hash: Hash,
    target_size: u64,
}

impl Input {
    fn changed(&self) -> bool {
        self.target_hash != self.base.hash
    }

    fn target_identity(&self) -> (u64, blake3::Hash) {
        (self.target_size, (*self.target_hash.as_bytes()).into())
    }
}

impl TalosRepo {
    pub(super) fn prepare_polymesh_layouts(
        &self,
        targets: &BTreeSet<String>,
        ignore: &IgnoreMatcher,
        head: &BTreeMap<String, TreeEntry>,
        branch: &str,
        opts: &AddOptions,
    ) -> BTreeMap<String, Layout> {
        let mut layouts = BTreeMap::new();
        if opts.force_raw_cdc || !self.config.codec.polymesh_delta {
            return layouts;
        }
        for points in targets {
            let Some((dir, "points")) = points.rsplit_once('/') else {
                continue;
            };
            if dir.rsplit('/').next() != Some("polyMesh") {
                continue;
            }
            let members = PolyMeshRole::BASE_NAMES.map(|name| format!("{dir}/{name}"));
            if !members
                .iter()
                .all(|rel| targets.contains(rel) && !ignore.is_ignored(rel))
            {
                continue;
            }
            match self.prepare_polymesh_dir(dir, members, head, branch) {
                Ok(candidate) => layouts.extend(candidate),
                Err(err) => {
                    tracing::debug!("polyMesh delta unavailable for {dir}: {err}");
                }
            }
        }
        layouts
    }

    fn prepare_polymesh_dir(
        &self,
        dir: &str,
        members: [String; 5],
        head: &BTreeMap<String, TreeEntry>,
        branch: &str,
    ) -> Result<Vec<(String, Layout)>> {
        let mut timing = Timer::start();
        let mut inputs = Vec::with_capacity(members.len());
        let mut all_unchanged = true;
        for rel in members {
            let Some(entry) = head.get(&rel) else {
                return Ok(Vec::new());
            };
            // The staging loop enforces locks too; never use a locked sibling
            // to build a candidate that might be published ahead of that check.
            if let Some(lock) = self.index.get_lock(&rel)? {
                if lock.branch != branch || !self.owns_lock(&lock.owner) {
                    return Ok(Vec::new());
                }
            }
            let meta = fs::symlink_metadata(self.abs_path(&rel))?;
            if !meta.is_file() || meta.len() == 0 {
                return Ok(Vec::new());
            }
            let art = self.get_artifact(&entry.artifact_id)?;
            let base = self.load_layout(&art.content_hash)?;
            let LayoutBody::RawCdc { chunks } = base.body else {
                return Ok(Vec::new());
            };
            if base.size_bytes != art.size_bytes {
                return Ok(Vec::new());
            }
            validate_polymesh_chunks(base.size_bytes, &chunks)?;
            if all_unchanged {
                all_unchanged = match self.index.get_working_stat(&rel)? {
                    Some(stat) => {
                        matches_working_stat(&stat, entry.artifact_id, &self.abs_path(&rel), &meta)?
                    }
                    None => false,
                };
            }
            inputs.push(Input {
                rel,
                base: stream_meta(base.size_bytes, base.content_hash, &chunks)?,
                chunks,
                target_hash: Hash::ZERO,
                target_size: meta.len(),
            });
        }
        if all_unchanged {
            return Ok(Vec::new());
        }

        let mut changed = [false; 4];
        for (i, input) in inputs.iter_mut().enumerate() {
            input.target_hash = hash_file(&self.abs_path(&input.rel))?;
            if i < changed.len() {
                // Leave a previously stored representation for the same content
                // to the normal ingest path rather than creating an unneeded patch.
                changed[i] =
                    input.changed() && self.index.get_layout(&input.target_hash)?.is_none();
            }
        }
        let points_changed = changed[0];
        let topology_changed = changed[1..].iter().any(|&value| value);
        if !points_changed && !topology_changed {
            return Ok(Vec::new());
        }

        let scratch = tempfile::tempdir_in(&self.talos_dir)?;
        let base_dir = tempfile::tempdir_in(scratch.path())?;
        let target_dir = self.abs_path(dir);
        let points_patch = scratch.path().join("points.patch");
        let topo_patch = scratch.path().join("topology.patch");
        // If boundary or topology changed alongside points, validate that edit,
        // even when those target bytes already have storage representations.
        let pairing = (topology_changed || inputs[1..].iter().any(Input::changed))
            .then(|| scratch.path().join("pairing"));
        let base_points = base_dir.path().join("points");
        timing.lap("add.inspect_and_hash");
        write_stream(
            &self.chunks,
            &inputs[0].chunks,
            inputs[0].base.hash,
            &base_points,
        )?;
        timing.lap("add.base_points");
        points::encode_patch(
            &base_points,
            &target_dir.join("points"),
            &points_patch,
            pairing.as_deref(),
            scratch.path(),
            self.chunks.gpu,
        )?;
        timing.lap("add.point_patch");

        if points_changed {
            points::verify(&base_points, &points_patch, inputs[0].target_identity())?;
            timing.lap("add.point_trial");
        }
        if let Some(pairing) = pairing {
            for (name, input) in PolyMeshRole::BASE_NAMES[1..].iter().zip(&inputs[1..]) {
                write_stream(
                    &self.chunks,
                    &input.chunks,
                    input.base.hash,
                    &base_dir.path().join(name),
                )?;
            }
            timing.lap("add.base_topology");
            encode_with_gpu(
                base_dir.path(),
                &target_dir,
                &pairing,
                &topo_patch,
                scratch.path(),
                None,
                self.chunks.gpu,
            )?;
            timing.lap("add.topology_patch");
            fs::remove_file(pairing)?;
            verify_topology(
                base_dir.path(),
                &target_dir,
                &topo_patch,
                [1, 2, 3].map(|i| inputs[i].target_identity()),
            )?;
            timing.lap("add.topology_trial");
        } else {
            // For points-only revisions, the unchanged topology needs no patch.
            // Still require a supported mesh directory before publishing a delta.
            crate::polymesh::foam::Mesh::open_for_decode(&target_dir)?;
        }
        base_dir.close()?;
        timing.lap("add.clean_base");

        let mut layouts = Vec::new();
        if points_changed {
            layouts.extend(self.gainful_polymesh_patch(
                &inputs[..1],
                &[(PolyMeshRole::Points, &inputs[0])],
                &points_patch,
            )?);
            timing.lap("add.store_points");
        }
        if topology_changed {
            let outputs: Vec<_> = PolyMeshRole::OUTPUTS
                .into_iter()
                .zip(&inputs)
                .zip(changed)
                .skip(1)
                .filter_map(|(output, changed)| changed.then_some(output))
                .collect();
            layouts.extend(self.gainful_polymesh_patch(&inputs, &outputs, &topo_patch)?);
            timing.lap("add.store_topology");
        }
        Ok(layouts)
    }

    fn gainful_polymesh_patch(
        &self,
        base_files: &[Input],
        outputs: &[(PolyMeshRole, &Input)],
        patch_path: &Path,
    ) -> Result<Vec<(String, Layout)>> {
        let mut timing = Timer::start();
        let patch = map_file(patch_path)?;
        let mut delta_cost = CdcCost::default();
        let patch_refs = delta_cost.estimate(&self.chunks, &patch);
        let patch_meta = stream_meta(patch.len() as u64, Hash::of_bytes(&patch), &patch_refs)?;
        let mut chunks = Vec::new();
        let mut base = Vec::with_capacity(base_files.len());
        for input in base_files {
            base.push(input.base.clone());
            chunks.extend_from_slice(&input.chunks);
        }
        chunks.extend_from_slice(&patch_refs);

        // Finish the exact delta cost first; it bounds how much raw pricing is needed.
        let mut layouts = Vec::with_capacity(outputs.len());
        for &(role, input) in outputs {
            let layout = Layout::polymesh_delta_v1(
                input.target_hash,
                input.target_size,
                role,
                base.clone(),
                patch_meta.clone(),
                chunks.clone(),
            );
            layout.validate_polymesh_delta()?;
            delta_cost.add_layout(&layout)?;
            layouts.push((input.rel.clone(), layout));
        }

        timing.lap("store.price_delta");
        let mut raw_cost = CdcCost::default();
        let mut gainful = false;
        for &(_, input) in outputs {
            // Validate every target, even once the size comparison is settled.
            let raw = map_file(&self.abs_path(&input.rel))?;
            if raw.len() as u64 != input.target_size || Hash::of_bytes(&raw) != input.target_hash {
                return Ok(Vec::new());
            }
            timing.lap("store.recheck_target");
            if !gainful {
                gainful = raw_cost.raw_exceeds(
                    &self.chunks,
                    input.target_hash,
                    &raw,
                    delta_cost.bytes,
                )?;
                timing.lap("store.price_raw");
            }
        }
        // `raw_bytes` is a lower bound when pricing stopped early.
        tracing::debug!(
            gainful,
            delta_bytes = delta_cost.bytes,
            raw_bytes = raw_cost.bytes,
            raw_chunks_priced = raw_cost.seen.len(),
            "polyMesh patch size decision"
        );
        if !gainful {
            return Ok(Vec::new());
        }

        // Persist only a roundtrip-verified, gainful candidate. Raw estimates and
        // rejected patches never write chunks to the real CAS.
        for chunk in patch_refs {
            let start = chunk.offset as usize;
            let end = start + chunk.size as usize;
            if self.chunks.exists(&chunk.hash) {
                self.chunks.get(&chunk.hash)?;
            } else if delta_cost.incompressible.contains(&chunk.hash) {
                self.chunks
                    .put_incompressible(&chunk.hash, &patch[start..end])?;
            } else {
                self.chunks.put(&patch[start..end])?;
            }
        }
        timing.lap("store.persist_chunks");
        Ok(layouts)
    }
}

fn map_file(path: &Path) -> Result<Mmap> {
    // Same read-only snapshot assumption as the existing mmap-based ingest.
    Ok(unsafe { Mmap::map(&File::open(path)?)? })
}

fn stream_meta(size: u64, hash: Hash, chunks: &[ChunkRef]) -> Result<PolyMeshStream> {
    Ok(PolyMeshStream {
        size,
        hash,
        chunk_count: u32::try_from(chunks.len())
            .map_err(|_| TalosError::MeshCodec("too many polyMesh chunks".into()))?,
    })
}

/// Count new unique framed bytes, plus the canonical per-content layout object.
#[derive(Default)]
struct CdcCost {
    bytes: u64,
    seen: HashSet<Hash>,
    /// New chunks already found to be stored as raw frames.
    incompressible: HashSet<Hash>,
}

impl CdcCost {
    fn estimate(&mut self, store: &FsChunkStore, bytes: &[u8]) -> Vec<ChunkRef> {
        chunk_iter(bytes)
            .map(|slice| self.add_chunk(store, bytes, slice))
            .collect()
    }

    /// Add the cost of storing `bytes` as raw-cdc and report whether the total
    /// is strictly above `limit`. Costs only grow, so pricing stops as soon as
    /// that is known; `false` always means the total is exact.
    fn raw_exceeds(
        &mut self,
        store: &FsChunkStore,
        content_hash: Hash,
        bytes: &[u8],
        limit: u64,
    ) -> Result<bool> {
        let mut refs = Vec::new();
        for slice in chunk_iter(bytes) {
            refs.push(self.add_chunk(store, bytes, slice));
            if self.bytes > limit {
                return Ok(true);
            }
        }
        self.add_layout(&Layout::raw_cdc(content_hash, bytes.len() as u64, refs))?;
        Ok(self.bytes > limit)
    }

    fn add_chunk(&mut self, store: &FsChunkStore, bytes: &[u8], slice: ChunkSlice) -> ChunkRef {
        let raw = &bytes[slice.offset..slice.offset + slice.length];
        let hash = Hash::of_bytes(raw);
        if self.seen.insert(hash) && !store.exists(&hash) {
            self.bytes += compressed_frame_len(raw).unwrap_or_else(|| {
                self.incompressible.insert(hash);
                raw_frame_len(raw)
            });
        }
        ChunkRef {
            hash,
            offset: slice.offset as u64,
            size: slice.length as u64,
        }
    }

    fn add_layout(&mut self, layout: &Layout) -> Result<()> {
        let (_, encoded) = serialize_canonical(layout)?;
        self.bytes += encoded.len() as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: usize = 1024 * 1024;

    fn noise(len: usize, mut state: u64) -> Vec<u8> {
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (state >> 56) as u8
            })
            .collect()
    }

    fn exceeds(cost: &mut CdcCost, store: &FsChunkStore, bytes: &[u8], limit: u64) -> bool {
        cost.raw_exceeds(store, Hash::of_bytes(bytes), bytes, limit)
            .unwrap()
    }

    #[test]
    fn raw_pricing_stops_early_only_when_strictly_above_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();
        // Expensive prefix, then a long tail that is nearly free.
        let mut bytes = noise(3 * MIB, 1);
        bytes.resize(12 * MIB, 0);

        let mut exact = CdcCost::default();
        assert!(!exceeds(&mut exact, &store, &bytes, u64::MAX));
        let refs = store.put_stream(&bytes).unwrap();
        let unique: HashSet<_> = refs.iter().map(|chunk| chunk.hash).collect();
        let chunk_bytes: u64 = unique.iter().map(|h| store.disk_size(h).unwrap()).sum();
        let layout = Layout::raw_cdc(Hash::of_bytes(&bytes), bytes.len() as u64, refs);
        let layout_bytes = serialize_canonical(&layout).unwrap().1.len() as u64;
        assert_eq!(exact.bytes, chunk_bytes + layout_bytes);

        // Stored chunks are free, leaving only the layout.
        let mut stored = CdcCost::default();
        assert!(!exceeds(&mut stored, &store, &bytes, layout_bytes));
        assert_eq!(stored.bytes, layout_bytes);

        let empty = FsChunkStore::new(dir.path().join("empty")).unwrap();
        // A tie is not a gain, and the layout alone can decide the comparison.
        for (limit, expected) in [
            (exact.bytes, false),
            (exact.bytes - 1, true),
            (chunk_bytes, true),
        ] {
            let mut cost = CdcCost::default();
            assert_eq!(exceeds(&mut cost, &empty, &bytes, limit), expected);
            assert_eq!(cost.bytes, exact.bytes);
        }
        let mut early = CdcCost::default();
        assert!(exceeds(&mut early, &empty, &bytes, 1024));
        assert_eq!(early.seen.len(), 1);
        assert!(empty.list_all().unwrap().is_empty());
    }

    #[test]
    fn raw_pricing_deduplicates_across_outputs_until_late_new_data() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();
        let first = noise(2 * MIB, 2);
        let limit = first.len() as u64 + 64 * 1024;

        let mut cost = CdcCost::default();
        assert!(!exceeds(&mut cost, &store, &first, limit));
        let after_first = cost.bytes;
        assert!(!exceeds(&mut cost, &store, &first, limit));
        assert!(cost.bytes - after_first < 4096);
        assert!(exceeds(&mut cost, &store, &noise(MIB, 3), limit));
    }

    #[test]
    fn patch_decision_validates_every_target_and_writes_only_accepted_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let repo = TalosRepo::init(dir.path(), true).unwrap();
        let input = |rel: &str, seed: u64| {
            let base = noise(4096, seed);
            let target = noise(MIB, seed + 1);
            fs::write(repo.abs_path(rel), &target).unwrap();
            let chunks = repo.chunks.put_stream(&base).unwrap();
            Input {
                rel: rel.into(),
                base: stream_meta(base.len() as u64, Hash::of_bytes(&base), &chunks).unwrap(),
                chunks,
                target_hash: Hash::of_bytes(&target),
                target_size: target.len() as u64,
            }
        };
        let first = input("first", 10);
        let mut second = input("second", 20);
        let decide = |second: &Input, patch: &[u8]| {
            let path = dir.path().join("patch");
            fs::write(&path, patch).unwrap();
            let outputs = [
                (PolyMeshRole::Points, &first),
                (PolyMeshRole::Points, second),
            ];
            repo.gainful_polymesh_patch(std::slice::from_ref(&first), &outputs, &path)
                .unwrap()
        };
        let before = repo.chunks.list_all().unwrap().len();

        // Larger than both targets together: no gain.
        assert!(decide(&second, &noise(3 * MIB, 30)).is_empty());
        // The first target settles the comparison; the second must still match.
        let patch = noise(4096, 40);
        let target_hash = std::mem::replace(&mut second.target_hash, Hash::ZERO);
        assert!(decide(&second, &patch).is_empty());
        assert_eq!(repo.chunks.list_all().unwrap().len(), before);

        second.target_hash = target_hash;
        assert_eq!(decide(&second, &patch).len(), 2);
        assert_eq!(repo.chunks.list_all().unwrap().len(), before + 1);
        let patch_hash = Hash::of_bytes(&patch);
        assert_eq!(repo.chunks.get(&patch_hash).unwrap(), patch);
        // Same raw frame a normal `put` would have produced.
        assert_eq!(repo.chunks.get_framed(&patch_hash).unwrap()[0], 0);
    }
}
