//! One place that decides how a file's bytes are stored.

use std::path::Path;

use crate::cas::chunker::chunk_iter;
use crate::cas::{FsChunkStore, Hash, Layout, PolyMeshRole, SINGLE_CHUNK_THRESHOLD};
use crate::error::Result;
use crate::mesh::{encode_file, ugrid, EncodeOutcome, FallbackReason, MeshCodecConfig};
use crate::objects::ArtifactKind;
use crate::repo::config::AdaptiveScope;
use crate::streams::separated::Separated;
use crate::streams::unpack::find;

mod cdb;
mod compound;
mod cost;
mod forms;
mod hdf5;
mod native;
mod records;
mod regions;
mod solidworks;
mod stl;
mod streams;
#[cfg(test)]
mod tests;
mod zip;

use cost::Priced;
use regions::Regions;
use streams::StreamPlan;

const MAX_ADAPTIVE_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// Finds reusable boundaries in one container family.
struct StructureAdapter {
    name: &'static str,
    /// Used unless structure-aware storage is switched off.
    qualified: bool,
    recognizes: fn(&[u8]) -> bool,
    scan: fn(&[u8]) -> Option<Regions>,
}

const ADAPTERS: &[StructureAdapter] = &[
    StructureAdapter {
        name: "zip",
        qualified: false,
        recognizes: zip::recognizes,
        scan: zip::scan,
    },
    StructureAdapter {
        name: "compound",
        qualified: false,
        recognizes: compound::recognizes,
        scan: compound::scan,
    },
    StructureAdapter {
        name: "solidworks",
        qualified: false,
        recognizes: solidworks::recognizes,
        scan: solidworks::scan,
    },
    StructureAdapter {
        name: "hdf5",
        qualified: false,
        recognizes: hdf5::recognizes,
        scan: hdf5::scan,
    },
    StructureAdapter {
        name: "blender",
        qualified: false,
        recognizes: native::is_blender,
        scan: native::blender,
    },
    StructureAdapter {
        name: "maya-binary",
        qualified: false,
        recognizes: native::is_maya,
        scan: native::maya,
    },
    StructureAdapter {
        name: "maya-ascii",
        qualified: false,
        recognizes: records::is_maya,
        scan: records::maya,
    },
    StructureAdapter {
        name: "step",
        qualified: true,
        recognizes: records::is_step,
        scan: records::step,
    },
    StructureAdapter {
        name: "ansys-cdb",
        qualified: false,
        recognizes: cdb::recognizes,
        scan: cdb::scan,
    },
];

/// Codec choices that apply to one ingest.
#[derive(Clone, Copy)]
pub(super) struct CodecPolicy<'a> {
    pub mesh: &'a MeshCodecConfig,
    pub adaptive: AdaptiveScope,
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

    fn adapts(&self, bytes: &[u8]) -> bool {
        match self.adaptive {
            AdaptiveScope::None => false,
            AdaptiveScope::Qualified => ADAPTERS
                .iter()
                .any(|adapter| adapter.qualified && (adapter.recognizes)(bytes)),
            AdaptiveScope::All => true,
        }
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
        if self.adaptive == AdaptiveScope::All
            && !(self.mesh.ugrid && ugrid::is_ugrid_path(rel_path))
            && Self::is_stl(rel_path, kind)
            && stl::eligible(bytes, self.mesh)
        {
            return stl::encode(rel_path, kind, bytes, self.mesh, store, stl::CAPTURE_LIMITS);
        }
        if self.adapts(bytes)
            && !self.is_mesh_input(rel_path, kind)
            && !PolyMeshRole::is_base_path(rel_path)
        {
            if let Some(plan) = structured_plan(bytes, store)? {
                return Ok(EncodeOutcome {
                    layout: plan.persist(store)?,
                    semantic_meta: None,
                    fallback_reason: Some(FallbackReason::NotBinaryStl),
                });
            }
        }
        encode_file(rel_path, kind, bytes, self.mesh, store)
    }
}

/// The cheapest structure-aware plan for a file, with everything needed to store it.
struct Plan<'a> {
    bytes: &'a [u8],
    parts: Separated<'a>,
    kind: PlanKind,
    new_bytes: u64,
    reuses: bool,
}

enum PlanKind {
    Cuts(Priced),
    Streams(StreamPlan, u32),
}

impl PlanKind {
    fn transforms(&self) -> bool {
        matches!(self, Self::Streams(plan, _) if plan.transforms())
    }
}

impl Plan<'_> {
    fn persist(self, store: &FsChunkStore) -> Result<Layout> {
        match self.kind {
            PlanKind::Cuts(plan) => plan.persist(store, self.bytes),
            PlanKind::Streams(plan, average) => plan.persist(store, &self.parts, average),
        }
    }
}

fn structured_plan<'a>(bytes: &'a [u8], store: &FsChunkStore) -> Result<Option<Plan<'a>>> {
    if bytes.len() <= SINGLE_CHUNK_THRESHOLD || bytes.len() > MAX_ADAPTIVE_BYTES {
        return Ok(None);
    }
    let adapter = ADAPTERS.iter().find(|a| (a.recognizes)(bytes));
    let name = adapter.map_or("generic", |adapter| adapter.name);
    let regions = adapter.and_then(|adapter| (adapter.scan)(bytes));
    if adapter.is_some() && regions.is_none() {
        tracing::debug!(adapter = name, "container structure declined");
    }
    let content_hash = Hash::of_bytes(bytes);
    let recognized = regions.is_some();
    let regions = regions.unwrap_or_default();
    let parts = records::is_step(bytes)
        .then(|| Separated::references(bytes))
        .flatten()
        .unwrap_or_else(|| {
            let found = find(bytes, &regions.payloads, forms::worth_unpacking);
            Separated::new(bytes, found, &regions.edges())
        });

    let mut best = None;
    let mut new_bytes = u64::MAX;
    for average in streams::averages(bytes.len()) {
        let limit = new_bytes.saturating_sub(1);
        let plan = streams::price(store, content_hash, bytes.len(), &parts, average, limit)?;
        if let Some(plan) = plan {
            new_bytes = plan.new_bytes;
            best = Some((plan.reuses, PlanKind::Streams(plan, average)));
        }
    }
    if let Some(slices) = regions.slices(bytes) {
        let limit = new_bytes.saturating_sub(1);
        let plan = cost::price(store, content_hash, bytes, slices.into_iter(), limit)?;
        if let Some(plan) = plan {
            new_bytes = plan.new_bytes;
            best = Some((plan.reuses, PlanKind::Cuts(plan)));
        }
    }
    let Some((reuses, kind)) = best else {
        return Ok(None);
    };
    let starts_history = !reuses && (recognized || kind.transforms());
    let ordinary = cost::price(
        store,
        content_hash,
        bytes,
        chunk_iter(bytes),
        cost::refusal_limit(new_bytes, starts_history),
    )?;
    let plan = Plan {
        bytes,
        parts,
        kind,
        new_bytes,
        reuses,
    };
    tracing::debug!(
        adapter = name,
        layout = match &plan.kind {
            PlanKind::Cuts(_) => "cuts",
            PlanKind::Streams(..) => "streams",
        },
        structured = plan.new_bytes,
        reuses = plan.reuses,
        ordinary = ordinary.as_ref().map(|priced| priced.new_bytes),
        "container storage plan"
    );
    Ok(ordinary.is_none().then_some(plan))
}
