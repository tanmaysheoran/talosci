//! Talos Mesh Codec (`mesh-cells-v1`) — lossless, byte-exact, spatially chunked
//! triangle mesh storage & diff engine (MESH_CODEC_PLAN.md).

pub mod aux;
pub mod bits;
pub mod canon;
pub mod cell;
pub mod diff;
pub mod head;
pub mod key;
pub mod meta;
pub mod normals;
pub mod ord;
pub mod preview;
mod ranked;
pub mod segment;
pub mod stl;
pub(crate) mod ugrid;

use std::path::Path;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::cas::polymesh_delta::{decode_raw_file, PolyMeshDecoder};
use crate::cas::{
    atomic_write, AuxStreamLayout, CellLayoutEntry, ChunkRef, ChunkSink, ChunkSource, Hash,
    HeadRef, Layout, LayoutBody, NormalMeta, OrdStreamLayout, UgridHeader, SINGLE_CHUNK_THRESHOLD,
};
use crate::error::{Result, TalosError};
use crate::mesh::aux::{
    decode_aux_section_body, encode_aux_section, scan_section_ranges, CellAuxData,
};
use crate::mesh::canon::{canonicalize_and_sort, compute_geom_hash, unrotate_triangle};
use crate::mesh::cell::{decode_cell_geom, encode_cell_geom};
use crate::mesh::head::{decode_head_blob, encode_head_blob, HeadBlob};
use crate::mesh::meta::{
    compute_semantic_meta_from_canonical, compute_semantic_meta_from_stl, MeshSemanticMeta,
};
use crate::mesh::normals::{choose_best_predictor, predict_cross_f32, predict_normal};
use crate::mesh::ord::{decode_ord_section_body, encode_ord_section};
use crate::mesh::segment::segment_into_cells;
use crate::mesh::stl::{
    detect_binary_stl_count, parse_binary_stl, write_triangle_record, BinaryStl, STL_HEADER_LEN,
    STL_PREAMBLE_LEN, STL_TRIANGLE_BYTES,
};
use crate::objects::ArtifactKind;

pub const FRONTEND_STL_BINARY: &str = "stl-binary";
pub const DEFAULT_MAX_MESH_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// Recorded fallback reasons per MESH_CODEC_PLAN.md §4.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackReason {
    NotBinaryStl,
    /// Not a supported, unambiguous and internally consistent binary UGRID.
    NotUgrid,
    TooSmall,
    TooLarge,
    ZeroTriangles,
    RoundtripMismatch,
    NoSizeGain,
    CodecDisabled,
    EncoderError,
    /// The adaptive mesh candidate exceeded the memory budget used to price it.
    CandidateLimit,
}

impl FallbackReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotBinaryStl => "not_binary_stl",
            Self::NotUgrid => "not_ugrid",
            Self::TooSmall => "too_small",
            Self::TooLarge => "too_large",
            Self::ZeroTriangles => "zero_triangles",
            Self::RoundtripMismatch => "roundtrip_mismatch",
            Self::NoSizeGain => "no_size_gain",
            Self::CodecDisabled => "codec_disabled",
            Self::EncoderError => "encoder_error",
            Self::CandidateLimit => "candidate_limit",
        }
    }
}

/// Configuration controlling `mesh-cells-v1` and `ugrid-v1` encoding eligibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshCodecConfig {
    /// Turns off every codec here, including an opted-in `ugrid`.
    pub enabled: bool,
    pub max_bytes: usize,
    /// Enforces `size > 64 KiB` per MESH_CODEC_PLAN.md §4.2 rule 3.
    pub enforce_min_size: bool,
    /// Enforces total codec bytes < original file size per §9.1 step 12.
    pub enforce_size_gate: bool,
    /// Test hook (§11.5) to force `roundtrip_mismatch` fallback.
    pub force_roundtrip_mismatch: bool,
    /// Opt in to `ugrid-v1` for `.ugrid` files.
    #[serde(default)]
    pub ugrid: bool,
}

impl Default for MeshCodecConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_bytes: DEFAULT_MAX_MESH_BYTES,
            enforce_min_size: true,
            enforce_size_gate: true,
            force_roundtrip_mismatch: false,
            ugrid: false,
        }
    }
}

/// Result of ingesting a file with optional `mesh-cells-v1` encoding.
#[derive(Debug, Clone)]
pub struct EncodeOutcome {
    pub layout: Layout,
    pub semantic_meta: Option<MeshSemanticMeta>,
    pub fallback_reason: Option<FallbackReason>,
}

/// Inspect summary returned by `talos mesh inspect`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshInspectReport {
    pub content_hash: Hash,
    pub encoding: String,
    pub size_bytes: u64,
    pub fallback_reason: Option<String>,
    pub geom_hash: Option<Hash>,
    pub triangle_count: Option<u32>,
    pub cell_count: Option<usize>,
    pub normal_predictor: Option<u8>,
    pub head_bytes: Option<u64>,
    pub geom_bytes: Option<u64>,
    pub aux_mode: Option<String>,
    pub aux_bytes: Option<u64>,
    pub ord_mode: Option<String>,
    pub ord_bytes: Option<u64>,
    pub total_codec_bytes: Option<u64>,
    pub bytes_per_triangle: Option<f64>,
    /// File variant and element counts of a `ugrid-v1` layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ugrid: Option<UgridHeader>,
}

/// Inspect a `Layout` and optional fallback reason into a structured report.
pub fn inspect_layout(layout: &Layout, fallback_reason: Option<String>) -> MeshInspectReport {
    let stream_report = |cell_count, total, fallback_reason| MeshInspectReport {
        content_hash: layout.content_hash,
        encoding: layout.encoding_name().to_string(),
        size_bytes: layout.size_bytes,
        fallback_reason,
        geom_hash: None,
        triangle_count: None,
        cell_count,
        normal_predictor: None,
        head_bytes: None,
        geom_bytes: None,
        aux_mode: None,
        aux_bytes: None,
        ord_mode: None,
        ord_bytes: None,
        total_codec_bytes: Some(total),
        bytes_per_triangle: None,
        ugrid: None,
    };
    let chunk_total = |chunks: &[ChunkRef]| {
        chunks
            .iter()
            .fold(0u64, |total, c| total.saturating_add(c.size))
    };
    match &layout.body {
        LayoutBody::RawCdc { chunks } => {
            stream_report(Some(chunks.len()), chunk_total(chunks), fallback_reason)
        }
        LayoutBody::UgridV1 { grid, chunks } => MeshInspectReport {
            ugrid: Some(*grid),
            ..stream_report(None, chunk_total(chunks), fallback_reason)
        },
        LayoutBody::AdaptiveStreamsV1 { chunks, .. } => {
            stream_report(Some(chunks.len()), chunk_total(chunks), fallback_reason)
        }
        LayoutBody::PolyMeshDeltaV1 { patch, .. } => {
            stream_report(None, patch.size, fallback_reason)
        }
        LayoutBody::MeshCellsV1 {
            geom_hash,
            triangle_count,
            head,
            normals,
            cells,
            aux,
            ord,
            ..
        } => {
            let geom_bytes: u64 = cells.iter().map(|c| c.geom_size).sum();
            let (aux_mode, aux_bytes) = match aux {
                AuxStreamLayout::Trivial => ("trivial".to_string(), 0),
                AuxStreamLayout::Stream { size, .. } => ("stream".to_string(), *size),
            };
            let (ord_mode, ord_bytes) = match ord {
                OrdStreamLayout::Identity => ("identity".to_string(), 0),
                OrdStreamLayout::Stream { size, .. } => ("stream".to_string(), *size),
            };
            let total = head.size + geom_bytes + aux_bytes + ord_bytes;
            let bpt = if *triangle_count > 0 {
                Some((total as f64) / (*triangle_count as f64))
            } else {
                None
            };
            MeshInspectReport {
                content_hash: layout.content_hash,
                encoding: layout.encoding_name().to_string(),
                size_bytes: layout.size_bytes,
                fallback_reason,
                geom_hash: Some(*geom_hash),
                triangle_count: Some(*triangle_count),
                cell_count: Some(cells.len()),
                normal_predictor: Some(normals.predictor),
                head_bytes: Some(head.size),
                geom_bytes: Some(geom_bytes),
                aux_mode: Some(aux_mode),
                aux_bytes: Some(aux_bytes),
                ord_mode: Some(ord_mode),
                ord_bytes: Some(ord_bytes),
                total_codec_bytes: Some(total),
                bytes_per_triangle: bpt,
                ugrid: None,
            }
        }
    }
}

mod encode;
pub use encode::*;
mod decode;
pub(crate) mod verify;
pub use decode::*;
mod geometry;
pub use geometry::*;
#[cfg(test)]
mod tests;
