//! Opt-in directory prepass for `TalosRepo::add`. It prepares storage layouts only;
//! each selected path still goes through normal artifact creation and staging.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::path::Path;

use memmap2::Mmap;

use super::{file_mtime_ns, hash_file, AddOptions, IgnoreMatcher, TalosRepo, TreeEntry};
use crate::cas::layout::validate_polymesh_chunks;
use crate::cas::polymesh_delta::write_stream;
use crate::cas::store::encode_chunk_frame;
use crate::cas::{
    chunk_ranges, serialize_canonical, ChunkRef, ChunkSink, ChunkSource, FsChunkStore, Hash,
    Layout, LayoutBody, PolyMeshRole, PolyMeshStream,
};
use crate::error::{Result, TalosError};
use crate::polymesh::{decode_topology, encode_topology, points};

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

    fn verify_output(&self, path: &Path) -> Result<()> {
        if fs::metadata(path)?.len() != self.target_size || hash_file(path)? != self.target_hash {
            return Err(TalosError::MeshCodec(format!(
                "polyMesh roundtrip mismatch for '{}'",
                self.rel
            )));
        }
        Ok(())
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
            all_unchanged &= self.index.get_working_stat(&rel)?.is_some_and(|stat| {
                stat.hydrated
                    && stat.artifact_id == entry.artifact_id
                    && stat.size_bytes == meta.len()
                    && stat.mtime_ns == file_mtime_ns(&meta)
            });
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
        let pairing = scratch.path().join("pairing");
        let base_points = base_dir.path().join("points");
        write_stream(
            &self.chunks,
            &inputs[0].chunks,
            inputs[0].base.hash,
            &base_points,
        )?;
        points::encode(
            &base_points,
            &target_dir.join("points"),
            &points_patch,
            &pairing,
            scratch.path(),
        )?;

        if points_changed {
            let restored = scratch.path().join("restored-points");
            points::decode(&base_points, &points_patch, &restored)?;
            inputs[0].verify_output(&restored)?;
            fs::remove_file(restored)?;
        }
        // If boundary or topology changed alongside points, validate that edit,
        // even when those target bytes already have storage representations.
        if topology_changed || inputs[1..].iter().any(Input::changed) {
            for (name, input) in PolyMeshRole::BASE_NAMES[1..].iter().zip(&inputs[1..]) {
                write_stream(
                    &self.chunks,
                    &input.chunks,
                    input.base.hash,
                    &base_dir.path().join(name),
                )?;
            }
            encode_topology(
                base_dir.path(),
                &target_dir,
                &pairing,
                &topo_patch,
                scratch.path(),
            )?;
            let restored = scratch.path().join("restored-topology");
            decode_topology(base_dir.path(), &topo_patch, &restored)?;
            for (role, input) in PolyMeshRole::OUTPUTS[1..].iter().zip(&inputs[1..4]) {
                let path = restored.join(role.file_name());
                input.verify_output(&path)?;
                fs::remove_file(path)?;
            }
        } else {
            // For points-only revisions, the unchanged topology needs no patch.
            // Still require a supported mesh directory before publishing a delta.
            crate::polymesh::foam::Mesh::open(&target_dir)?;
        }
        base_dir.close()?;
        fs::remove_file(pairing)?;

        let mut layouts = Vec::new();
        if points_changed {
            layouts.extend(self.gainful_polymesh_patch(
                &inputs[..1],
                &[(PolyMeshRole::Points, &inputs[0])],
                &points_patch,
            )?);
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
        }
        Ok(layouts)
    }

    fn gainful_polymesh_patch(
        &self,
        base_files: &[Input],
        outputs: &[(PolyMeshRole, &Input)],
        patch_path: &Path,
    ) -> Result<Vec<(String, Layout)>> {
        let patch = map_file(patch_path)?;
        let mut delta_cost = CdcCost::default();
        let patch_refs = delta_cost.estimate(&self.chunks, &patch)?;
        let patch_meta = stream_meta(patch.len() as u64, Hash::of_bytes(&patch), &patch_refs)?;
        let mut chunks = Vec::new();
        let mut base = Vec::with_capacity(base_files.len());
        for input in base_files {
            base.push(input.base.clone());
            chunks.extend_from_slice(&input.chunks);
        }
        chunks.extend_from_slice(&patch_refs);

        let mut raw_cost = CdcCost::default();
        let mut layouts = Vec::new();
        for &(role, input) in outputs {
            let raw = map_file(&self.abs_path(&input.rel))?;
            if raw.len() as u64 != input.target_size || Hash::of_bytes(&raw) != input.target_hash {
                return Ok(Vec::new());
            }
            let raw_refs = raw_cost.estimate(&self.chunks, &raw)?;
            raw_cost.add_layout(&Layout::raw_cdc(
                input.target_hash,
                input.target_size,
                raw_refs,
            ))?;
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
        if delta_cost.bytes >= raw_cost.bytes {
            return Ok(Vec::new());
        }

        // Persist only a roundtrip-verified, gainful candidate. Raw estimates and
        // rejected patches never write chunks to the real CAS.
        for chunk in patch_refs {
            let start = chunk.offset as usize;
            let end = start + chunk.size as usize;
            if self.chunks.exists(&chunk.hash) {
                self.chunks.get(&chunk.hash)?;
            } else {
                self.chunks.put(&patch[start..end])?;
            }
        }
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
}

impl CdcCost {
    fn estimate(&mut self, store: &FsChunkStore, bytes: &[u8]) -> Result<Vec<ChunkRef>> {
        chunk_ranges(bytes)
            .into_iter()
            .map(|slice| {
                let raw = &bytes[slice.offset..slice.offset + slice.length];
                let hash = Hash::of_bytes(raw);
                if self.seen.insert(hash) && !store.exists(&hash) {
                    self.bytes += encode_chunk_frame(raw)?.len() as u64;
                }
                Ok(ChunkRef {
                    hash,
                    offset: slice.offset as u64,
                    size: slice.length as u64,
                })
            })
            .collect()
    }

    fn add_layout(&mut self, layout: &Layout) -> Result<()> {
        let (_, encoded) = serialize_canonical(layout)?;
        self.bytes += encoded.len() as u64;
        Ok(())
    }
}
