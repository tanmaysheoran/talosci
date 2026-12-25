//! One place that decides how a file's bytes are stored.

use std::path::Path;

use crate::cas::chunker::chunk_iter;
use crate::cas::{FsChunkStore, Hash, SINGLE_CHUNK_THRESHOLD};
use crate::error::Result;
use crate::mesh::{encode_file, ugrid, EncodeOutcome, FallbackReason, MeshCodecConfig};
use crate::objects::ArtifactKind;

mod cdb;
mod compound;
mod cost;
mod hdf5;
mod native;
mod records;
mod regions;
mod stl;
#[cfg(test)]
mod tests;
mod zip;

use cost::Priced;
use regions::Regions;

const MAX_ADAPTIVE_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// Finds reusable boundaries in one container family.
struct StructureAdapter {
    name: &'static str,
    recognizes: fn(&[u8]) -> bool,
    scan: fn(&[u8]) -> Option<Regions>,
}

const ADAPTERS: &[StructureAdapter] = &[
    StructureAdapter {
        name: "zip",
        recognizes: zip::recognizes,
        scan: zip::scan,
    },
    StructureAdapter {
        name: "compound",
        recognizes: compound::recognizes,
        scan: compound::scan,
    },
    StructureAdapter {
        name: "hdf5",
        recognizes: hdf5::recognizes,
        scan: hdf5::scan,
    },
    StructureAdapter {
        name: "blender",
        recognizes: native::is_blender,
        scan: native::blender,
    },
    StructureAdapter {
        name: "maya-binary",
        recognizes: native::is_maya,
        scan: native::maya,
    },
    StructureAdapter {
        name: "maya-ascii",
        recognizes: records::is_maya,
        scan: records::maya,
    },
    StructureAdapter {
        name: "step",
        recognizes: records::is_step,
        scan: records::step,
    },
    StructureAdapter {
        name: "ansys-cdb",
        recognizes: cdb::recognizes,
        scan: cdb::scan,
    },
];

/// Codec choices that apply to one ingest.
#[derive(Clone, Copy)]
pub(super) struct CodecPolicy<'a> {
    pub mesh: &'a MeshCodecConfig,
    pub adaptive: bool,
    pub replace_layout: bool,
}

impl CodecPolicy<'_> {
    pub(super) fn wants_mesh_codec(
        &self,
        rel_path: &str,
        kind: ArtifactKind,
        existing_fallback: Option<&str>,
    ) -> bool {
        self.mesh.enabled && existing_fallback.is_none() && self.is_mesh_input(rel_path, kind)
    }

    fn is_mesh_input(&self, rel_path: &str, kind: ArtifactKind) -> bool {
        (self.mesh.ugrid && ugrid::is_ugrid_path(rel_path)) || Self::is_stl(rel_path, kind)
    }

    fn is_stl(rel_path: &str, kind: ArtifactKind) -> bool {
        kind == ArtifactKind::CadStl
            || Path::new(rel_path)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("stl"))
    }

    /// Encode with the mesh codecs, a structure-aware `raw-cdc` layout, or ordinary `raw-cdc`.
    pub(super) fn encode(
        &self,
        rel_path: &str,
        kind: ArtifactKind,
        bytes: &[u8],
        store: &FsChunkStore,
    ) -> Result<EncodeOutcome> {
        if self.adaptive
            && !(self.mesh.ugrid && ugrid::is_ugrid_path(rel_path))
            && Self::is_stl(rel_path, kind)
            && stl::eligible(bytes, self.mesh)
        {
            return stl::encode(rel_path, kind, bytes, self.mesh, store, stl::CAPTURE_LIMITS);
        }
        if self.adaptive && !self.is_mesh_input(rel_path, kind) {
            if let Some(plan) = structured_plan(bytes, store)? {
                return Ok(EncodeOutcome {
                    layout: plan.persist(store, bytes)?,
                    semantic_meta: None,
                    fallback_reason: Some(FallbackReason::NotBinaryStl),
                });
            }
        }
        encode_file(rel_path, kind, bytes, self.mesh, store)
    }
}

fn structured_plan(bytes: &[u8], store: &FsChunkStore) -> Result<Option<Priced>> {
    if bytes.len() <= SINGLE_CHUNK_THRESHOLD || bytes.len() > MAX_ADAPTIVE_BYTES {
        return Ok(None);
    }
    let Some(adapter) = ADAPTERS.iter().find(|a| (a.recognizes)(bytes)) else {
        return Ok(None);
    };
    let Some(slices) = (adapter.scan)(bytes).and_then(|regions| regions.slices(bytes)) else {
        tracing::debug!(adapter = adapter.name, "container structure declined");
        return Ok(None);
    };
    let content_hash = Hash::of_bytes(bytes);
    let Some(plan) = cost::price(store, content_hash, bytes, slices.into_iter(), u64::MAX)? else {
        return Ok(None);
    };
    let ordinary = cost::price(
        store,
        content_hash,
        bytes,
        chunk_iter(bytes),
        plan.new_bytes,
    )?;
    tracing::debug!(
        adapter = adapter.name,
        structured = plan.new_bytes,
        ordinary = ordinary.as_ref().map(|priced| priced.new_bytes),
        "container storage plan"
    );
    Ok(ordinary.is_none().then_some(plan))
}
