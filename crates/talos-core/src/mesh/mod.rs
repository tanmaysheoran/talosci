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
pub const DEFAULT_MAX_MESH_BYTES: usize = 2 * 1024 * 1024 * 1024; // 2 GiB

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
        // Report the patch stream before CAS framing, without the borrowed raw base.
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

/// Encode bytes into `mesh-cells-v1` (or opted-in `ugrid-v1`) if eligible and verified,
/// otherwise fall back safely to `raw-cdc`.
pub fn encode_file<S: ChunkSink + ChunkSource + ?Sized>(
    rel_path: &str,
    kind: ArtifactKind,
    bytes: &[u8],
    cfg: &MeshCodecConfig,
    sink: &S,
) -> Result<EncodeOutcome> {
    let content_hash = Hash::of_bytes(bytes);

    let fallback_raw =
        |reason: FallbackReason, meta: Option<MeshSemanticMeta>| -> Result<EncodeOutcome> {
            let chunks = sink.put_stream(bytes)?;
            let layout = Layout::raw_cdc(content_hash, bytes.len() as u64, chunks);
            Ok(EncodeOutcome {
                layout,
                semantic_meta: meta,
                fallback_reason: Some(reason),
            })
        };

    if cfg.ugrid && ugrid::is_ugrid_path(rel_path) {
        return match ugrid::encode(rel_path, bytes, content_hash, cfg, sink)? {
            Ok(layout) => Ok(EncodeOutcome {
                layout,
                semantic_meta: None,
                fallback_reason: None,
            }),
            Err(reason) => fallback_raw(reason, None),
        };
    }

    let is_stl_ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("stl"))
        .unwrap_or(false);

    if !is_stl_ext && kind != ArtifactKind::CadStl {
        return fallback_raw(FallbackReason::NotBinaryStl, None);
    }

    // Forced raw storage must also respect the semantic inspection memory limit.
    if bytes.len() > cfg.max_bytes {
        return fallback_raw(FallbackReason::TooLarge, None);
    }

    if !cfg.enabled {
        let meta = parse_binary_stl(bytes)
            .ok()
            .map(|stl| compute_semantic_meta_from_stl(&stl));
        return fallback_raw(FallbackReason::CodecDisabled, meta);
    }

    let Some(n) = detect_binary_stl_count(bytes) else {
        return fallback_raw(FallbackReason::NotBinaryStl, None);
    };

    if n == 0 {
        let meta = parse_binary_stl(bytes)
            .ok()
            .map(|stl| compute_semantic_meta_from_stl(&stl));
        return fallback_raw(FallbackReason::ZeroTriangles, meta);
    }

    if cfg.enforce_min_size && bytes.len() <= SINGLE_CHUNK_THRESHOLD {
        let meta = parse_binary_stl(bytes)
            .ok()
            .map(|stl| compute_semantic_meta_from_stl(&stl));
        return fallback_raw(FallbackReason::TooSmall, meta);
    }

    let stl = match parse_binary_stl(bytes) {
        Ok(s) => s,
        Err(_) => return fallback_raw(FallbackReason::NotBinaryStl, None),
    };

    match encode_binary_stl_inner(&stl, content_hash, bytes.len(), cfg, sink) {
        Ok(outcome) => Ok(outcome),
        Err(err) => {
            warn!("mesh-cells-v1 encoder error on {rel_path}, falling back to raw-cdc: {err}");
            let meta = compute_semantic_meta_from_stl(&stl);
            fallback_raw(FallbackReason::EncoderError, Some(meta))
        }
    }
}

/// Core `mesh-cells-v1` encoder directly from a parsed `BinaryStl` (used by `encode_file` and tests).
pub fn encode_binary_stl<S: ChunkSink + ?Sized>(
    stl: &BinaryStl,
    cfg: &MeshCodecConfig,
    sink: &S,
) -> Result<EncodeOutcome> {
    let raw = stl.to_bytes();
    let content_hash = Hash::of_bytes(&raw);
    encode_binary_stl_inner(stl, content_hash, raw.len(), cfg, sink)
}

struct EncodedCellBundle {
    geom_bytes: Vec<u8>,
    tri_count: u32,
    vert_count: u32,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    aux_bytes: Vec<u8>,
    aux_trivial: bool,
    ord_bytes: Vec<u8>,
    ord_identity: bool,
}

fn encode_binary_stl_inner<S: ChunkSink + ?Sized>(
    stl: &BinaryStl,
    content_hash: Hash,
    original_len: usize,
    cfg: &MeshCodecConfig,
    sink: &S,
) -> Result<EncodeOutcome> {
    if stl.declared_count == 0 {
        let raw = stl.to_bytes();
        let chunks = sink.put_stream(&raw)?;
        return Ok(EncodeOutcome {
            layout: Layout::raw_cdc(content_hash, original_len as u64, chunks),
            semantic_meta: Some(compute_semantic_meta_from_stl(stl)),
            fallback_reason: Some(FallbackReason::ZeroTriangles),
        });
    }

    // Steps 4–6: canonicalize, sort, geom_hash, choose normal predictor.
    let sorted = canonicalize_and_sort(stl);
    let geom_hash = compute_geom_hash(&sorted);
    let predictor = choose_best_predictor(stl);
    let semantic_meta = compute_semantic_meta_from_canonical(&sorted);

    // Step 7: segment into spatial Morton cells.
    let cell_ranges = segment_into_cells(&sorted);

    // Step 8: encode GEOM, AUX, ORD per cell in parallel.
    let bundles: Result<Vec<EncodedCellBundle>> = cell_ranges
        .par_iter()
        .map(|range| {
            let cell_tris = &sorted[range.clone()];
            let geom = encode_cell_geom(cell_tris)?;

            let mut rots = Vec::with_capacity(cell_tris.len());
            let mut normal_residuals = Vec::with_capacity(cell_tris.len());
            let mut attrs = Vec::with_capacity(cell_tris.len());
            let mut dests = Vec::with_capacity(cell_tris.len());
            let mut ord_identity = true;

            for (local_idx, t) in cell_tris.iter().enumerate() {
                let canon_idx = (range.start + local_idx) as u32;
                let fidx = t.file_idx as usize;
                if t.file_idx != canon_idx {
                    ord_identity = false;
                }
                rots.push(t.rot);
                let orig_verts = stl.vertices[fidx];
                let pred = predict_normal(predictor, orig_verts)?;
                let stored = stl.normals[fidx];
                normal_residuals.push([
                    stored[0] ^ pred[0],
                    stored[1] ^ pred[1],
                    stored[2] ^ pred[2],
                ]);
                attrs.push(stl.attrs[fidx]);
                dests.push(t.file_idx);
            }

            let aux_data = CellAuxData {
                rots,
                normal_residuals,
                attrs,
            };
            let aux_trivial = aux_data.is_trivial();
            let aux_bytes = encode_aux_section(&aux_data)?;
            let ord_bytes = encode_ord_section(&dests)?;

            Ok(EncodedCellBundle {
                geom_bytes: geom.bytes,
                tri_count: geom.tri_count,
                vert_count: geom.vert_count,
                bbox_min: geom.bbox_min,
                bbox_max: geom.bbox_max,
                aux_bytes,
                aux_trivial,
                ord_bytes,
                ord_identity,
            })
        })
        .collect();
    let bundles = bundles?;

    let head_blob = encode_head_blob(&HeadBlob {
        header: stl.header,
        declared_count: stl.declared_count,
        trailer: stl.trailer.clone(),
    });

    let all_aux_trivial = bundles.iter().all(|b| b.aux_trivial);
    let all_ord_identity = bundles.iter().all(|b| b.ord_identity);

    let aux_stream: Vec<u8> = if all_aux_trivial {
        Vec::new()
    } else {
        let cap: usize = bundles.iter().map(|b| b.aux_bytes.len()).sum();
        let mut s = Vec::with_capacity(cap);
        for b in &bundles {
            s.extend_from_slice(&b.aux_bytes);
        }
        s
    };

    let ord_stream: Vec<u8> = if all_ord_identity {
        Vec::new()
    } else {
        let cap: usize = bundles.iter().map(|b| b.ord_bytes.len()).sum();
        let mut s = Vec::with_capacity(cap);
        for b in &bundles {
            s.extend_from_slice(&b.ord_bytes);
        }
        s
    };

    // Step 11: Verification gate (in-memory decode -> BLAKE3 == content_hash).
    let geom_slices: Vec<&[u8]> = bundles.iter().map(|b| b.geom_bytes.as_slice()).collect();
    let cell_counts: Vec<(u32, u32)> = bundles
        .iter()
        .map(|b| (b.tri_count, b.vert_count))
        .collect();
    let verified_ok = if cfg.force_roundtrip_mismatch {
        false
    } else {
        match decode_from_memory_blobs(
            &head_blob,
            &geom_slices,
            &cell_counts,
            if all_aux_trivial {
                None
            } else {
                Some(&aux_stream)
            },
            if all_ord_identity {
                None
            } else {
                Some(&ord_stream)
            },
            predictor,
            stl.declared_count,
            original_len as u64,
        ) {
            Ok(decoded_bytes) => Hash::of_bytes(&decoded_bytes) == content_hash,
            Err(_) => false,
        }
    };

    if !verified_ok {
        warn!(
            "mesh-cells-v1 verification gate failed (content_hash={}), falling back to raw-cdc",
            content_hash
        );
        let raw = stl.to_bytes();
        let chunks = sink.put_stream(&raw)?;
        return Ok(EncodeOutcome {
            layout: Layout::raw_cdc(content_hash, original_len as u64, chunks),
            semantic_meta: Some(semantic_meta),
            fallback_reason: Some(FallbackReason::RoundtripMismatch),
        });
    }

    // Step 12: Size gate (total codec blob bytes < original file size).
    let total_codec_bytes: usize = head_blob.len()
        + bundles.iter().map(|b| b.geom_bytes.len()).sum::<usize>()
        + aux_stream.len()
        + ord_stream.len();
    if cfg.enforce_size_gate && total_codec_bytes >= original_len {
        let raw = stl.to_bytes();
        let chunks = sink.put_stream(&raw)?;
        return Ok(EncodeOutcome {
            layout: Layout::raw_cdc(content_hash, original_len as u64, chunks),
            semantic_meta: Some(semantic_meta),
            fallback_reason: Some(FallbackReason::NoSizeGain),
        });
    }

    // Step 13: Write chunks through ChunkSink (GEOM single-chunk per cell; AUX/ORD via FastCDC; HEAD single chunk).
    let head_ref = sink.put(&head_blob)?;
    let mut cell_entries = Vec::with_capacity(bundles.len());
    for b in &bundles {
        let cref = sink.put(&b.geom_bytes)?;
        cell_entries.push(CellLayoutEntry {
            geom: cref.hash,
            geom_size: cref.size,
            tri_count: b.tri_count,
            vert_count: b.vert_count,
            bbox_min: b.bbox_min,
            bbox_max: b.bbox_max,
        });
    }

    let aux_layout = if all_aux_trivial {
        AuxStreamLayout::Trivial
    } else {
        let chunks = sink.put_stream(&aux_stream)?;
        AuxStreamLayout::Stream {
            size: aux_stream.len() as u64,
            chunks,
        }
    };

    let ord_layout = if all_ord_identity {
        OrdStreamLayout::Identity
    } else {
        let chunks = sink.put_stream(&ord_stream)?;
        OrdStreamLayout::Stream {
            size: ord_stream.len() as u64,
            chunks,
        }
    };

    let layout = Layout::mesh_cells_v1(
        content_hash,
        original_len as u64,
        FRONTEND_STL_BINARY.to_string(),
        geom_hash,
        stl.declared_count,
        HeadRef {
            hash: head_ref.hash,
            size: head_ref.size,
        },
        NormalMeta { predictor },
        cell_entries,
        aux_layout,
        ord_layout,
    );

    Ok(EncodeOutcome {
        layout,
        semantic_meta: Some(semantic_meta),
        fallback_reason: None,
    })
}

/// Byte-exact decoder for any `Layout`, verifying `content_hash`.
pub fn decode_layout<S: ChunkSource + ?Sized>(layout: &Layout, source: &S) -> Result<Vec<u8>> {
    let bytes = match &layout.body {
        LayoutBody::RawCdc { chunks } => source.get_stream(chunks)?,
        LayoutBody::PolyMeshDeltaV1 { .. } => {
            return PolyMeshDecoder::default().decode_bytes(layout, source);
        }
        LayoutBody::UgridV1 { .. } => return ugrid::decode_bytes(layout, source),
        LayoutBody::MeshCellsV1 {
            triangle_count,
            head,
            normals,
            cells,
            aux,
            ord,
            ..
        } => {
            let head_bytes = source.get(&head.hash)?;
            if head_bytes.len() as u64 != head.size {
                return Err(TalosError::MeshCodec("HEAD chunk size mismatch".into()));
            }
            let geom_blobs: Result<Vec<Vec<u8>>> =
                cells.par_iter().map(|c| source.get(&c.geom)).collect();
            let geom_blobs = geom_blobs?;
            for (c, b) in cells.iter().zip(geom_blobs.iter()) {
                if b.len() as u64 != c.geom_size {
                    return Err(TalosError::MeshCodec("GEOM chunk size mismatch".into()));
                }
            }
            let aux_stream = match aux {
                AuxStreamLayout::Trivial => None,
                AuxStreamLayout::Stream { size, chunks } => {
                    let s = source.get_stream(chunks)?;
                    if s.len() as u64 != *size {
                        return Err(TalosError::MeshCodec("AUX stream size mismatch".into()));
                    }
                    Some(s)
                }
            };
            let ord_stream = match ord {
                OrdStreamLayout::Identity => None,
                OrdStreamLayout::Stream { size, chunks } => {
                    let s = source.get_stream(chunks)?;
                    if s.len() as u64 != *size {
                        return Err(TalosError::MeshCodec("ORD stream size mismatch".into()));
                    }
                    Some(s)
                }
            };

            let geom_slices: Vec<&[u8]> = geom_blobs.iter().map(Vec::as_slice).collect();
            let cell_counts: Vec<(u32, u32)> =
                cells.iter().map(|c| (c.tri_count, c.vert_count)).collect();

            decode_from_memory_blobs(
                &head_bytes,
                &geom_slices,
                &cell_counts,
                aux_stream.as_deref(),
                ord_stream.as_deref(),
                normals.predictor,
                *triangle_count,
                layout.size_bytes,
            )?
        }
    };

    if bytes.len() as u64 != layout.size_bytes {
        return Err(TalosError::MeshCodec(format!(
            "decoded size mismatch: expected {}, got {}",
            layout.size_bytes,
            bytes.len()
        )));
    }
    let actual = Hash::of_bytes(&bytes);
    if actual != layout.content_hash {
        return Err(TalosError::ContentHashMismatch {
            expected: layout.content_hash.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(bytes)
}

/// Decode a `Layout` atomically to a workspace path (verifying `content_hash` before persisting).
pub fn decode_layout_to_file<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    dest_path: &Path,
) -> Result<()> {
    decode_layout_to_file_with_cache(layout, source, dest_path, &mut PolyMeshDecoder::default())
}

pub(crate) fn decode_layout_to_file_with_cache<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    dest_path: &Path,
    polymesh: &mut PolyMeshDecoder,
) -> Result<()> {
    match &layout.body {
        LayoutBody::RawCdc { chunks } => decode_raw_file(layout, chunks, source, dest_path),
        LayoutBody::PolyMeshDeltaV1 { .. } => polymesh.decode_file(layout, source, dest_path),
        LayoutBody::UgridV1 { .. } => ugrid::decode_file(layout, source, dest_path),
        LayoutBody::MeshCellsV1 { .. } => {
            let bytes = decode_layout(layout, source)?;
            atomic_write(dest_path, &bytes)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_from_memory_blobs(
    head_bytes: &[u8],
    geom_blobs: &[&[u8]],
    cell_counts: &[(u32, u32)],
    aux_stream: Option<&[u8]>,
    ord_stream: Option<&[u8]>,
    predictor: u8,
    expected_total_tris: u32,
    expected_total_bytes: u64,
) -> Result<Vec<u8>> {
    let head = decode_head_blob(head_bytes)?;
    if head.declared_count != expected_total_tris {
        return Err(TalosError::MeshCodec(format!(
            "HEAD declared_count {} != layout triangle_count {}",
            head.declared_count, expected_total_tris
        )));
    }

    let n = expected_total_tris as usize;
    let expected_len = STL_PREAMBLE_LEN
        .checked_add(
            n.checked_mul(STL_TRIANGLE_BYTES)
                .ok_or_else(|| TalosError::MeshCodec("STL body byte size overflow".into()))?,
        )
        .and_then(|v| v.checked_add(head.trailer.len()))
        .ok_or_else(|| TalosError::MeshCodec("STL total byte size overflow".into()))?;
    if expected_len as u64 != expected_total_bytes {
        return Err(TalosError::MeshCodec(format!(
            "computed STL size {expected_len} != layout size_bytes {expected_total_bytes}"
        )));
    }

    let mut tri_offsets = Vec::with_capacity(cell_counts.len());
    let mut sum_tris: u64 = 0;
    for &(tc, _) in cell_counts {
        tri_offsets.push(sum_tris as u32);
        sum_tris = sum_tris
            .checked_add(tc as u64)
            .ok_or_else(|| TalosError::MeshCodec("cell triangle sum overflow".into()))?;
    }
    if sum_tris != expected_total_tris as u64 {
        return Err(TalosError::MeshCodec(format!(
            "sum of cell tri_counts ({sum_tris}) != layout triangle_count ({expected_total_tris})"
        )));
    }

    let aux_ranges = match aux_stream {
        Some(s) => Some(scan_section_ranges(s, cell_counts.len())?),
        None => None,
    };
    let ord_ranges = match ord_stream {
        Some(s) => Some(scan_section_ranges(s, cell_counts.len())?),
        None => None,
    };

    type DecodedRecord = (u32, [u8; STL_TRIANGLE_BYTES]);
    // Decode every cell in parallel into (dest_idx, 50-byte record) pairs.
    let decoded_cells: Result<Vec<Vec<DecodedRecord>>> = (0..cell_counts.len())
        .into_par_iter()
        .map(|ci| {
            let (exp_tris, exp_verts) = cell_counts[ci];
            let geom = decode_cell_geom(geom_blobs[ci])?;
            if geom.triangles.len() != exp_tris as usize {
                return Err(TalosError::MeshCodec(format!(
                    "cell {ci} GEOM tri_count mismatch: expected {exp_tris}, got {}",
                    geom.triangles.len()
                )));
            }
            if geom.vertices.len() != exp_verts as usize {
                return Err(TalosError::MeshCodec(format!(
                    "cell {ci} GEOM vert_count mismatch: expected {exp_verts}, got {}",
                    geom.vertices.len()
                )));
            }

            let aux_data = match (&aux_stream, &aux_ranges) {
                (Some(s), Some(r)) => {
                    let (start, end) = r[ci];
                    Some(decode_aux_section_body(&s[start..end], exp_tris)?)
                }
                _ => None,
            };

            let ord_dests = match (&ord_stream, &ord_ranges) {
                (Some(s), Some(r)) => {
                    let (start, end) = r[ci];
                    Some(decode_ord_section_body(
                        &s[start..end],
                        exp_tris,
                        expected_total_tris,
                    )?)
                }
                _ => None,
            };

            let base_canon = tri_offsets[ci];
            let mut records = Vec::with_capacity(exp_tris as usize);

            for t in 0..(exp_tris as usize) {
                let [i0, i1, i2] = geom.triangles[t];
                let canon_verts = [
                    geom.vertices[i0 as usize],
                    geom.vertices[i1 as usize],
                    geom.vertices[i2 as usize],
                ];
                let (rot, nrm_res, attr) = match &aux_data {
                    Some(a) => (a.rots[t], a.normal_residuals[t], a.attrs[t]),
                    None => (0u8, [0u32, 0u32, 0u32], 0u16),
                };
                let file_verts = unrotate_triangle(canon_verts, rot);
                let pred = predict_normal(predictor, file_verts)?;
                let normal = [
                    pred[0] ^ nrm_res[0],
                    pred[1] ^ nrm_res[1],
                    pred[2] ^ nrm_res[2],
                ];
                let dest = match &ord_dests {
                    Some(d) => d[t],
                    None => base_canon + t as u32,
                };
                let mut rec = [0u8; STL_TRIANGLE_BYTES];
                write_triangle_record(&mut rec, normal, file_verts, attr);
                records.push((dest, rec));
            }
            Ok(records)
        })
        .collect();
    let decoded_cells = decoded_cells?;

    // Validate bijective permutation (every dest in 0..n used exactly once) and assemble output.
    let mut seen = vec![0u64; n.div_ceil(64)];
    let mut out = vec![0u8; expected_len];
    out[..STL_HEADER_LEN].copy_from_slice(&head.header);
    out[STL_HEADER_LEN..STL_PREAMBLE_LEN].copy_from_slice(&head.declared_count.to_le_bytes());

    let mut written: usize = 0;
    for cell_recs in decoded_cells {
        for (dest, rec) in cell_recs {
            let d = dest as usize;
            if d >= n {
                return Err(TalosError::MeshCodec(
                    "decoded ORD dest out of bounds".into(),
                ));
            }
            let word = d >> 6;
            let bit = 1u64 << (d & 63);
            if (seen[word] & bit) != 0 {
                return Err(TalosError::MeshCodec(format!(
                    "duplicate ORD destination index {d}"
                )));
            }
            seen[word] |= bit;
            let off = STL_PREAMBLE_LEN + d * STL_TRIANGLE_BYTES;
            out[off..off + STL_TRIANGLE_BYTES].copy_from_slice(&rec);
            written += 1;
        }
    }
    if written != n {
        return Err(TalosError::MeshCodec(format!(
            "ORD permutation incomplete: wrote {written} of {n}"
        )));
    }
    let trailer_off = STL_PREAMBLE_LEN + n * STL_TRIANGLE_BYTES;
    out[trailer_off..].copy_from_slice(&head.trailer);

    Ok(out)
}

/// Rewrite a binary STL into canonical order + canonical rotation + predictor-1 normals + zero attributes
/// (`talos mesh canonicalize`, MESH_CODEC_PLAN.md §10.2 & §10.5).
pub fn canonicalize_stl_bytes(input_bytes: &[u8]) -> Result<Vec<u8>> {
    let stl = parse_binary_stl(input_bytes)?;
    let sorted = canonicalize_and_sort(&stl);

    let mut header = [0u8; STL_HEADER_LEN];
    let tag = b"talos-canonical-v1";
    header[..tag.len()].copy_from_slice(tag);

    let normals: Vec<[u32; 3]> = sorted
        .par_iter()
        .map(|t| predict_cross_f32(t.verts))
        .collect();
    let vertices: Vec<[[u32; 3]; 3]> = sorted.iter().map(|t| t.verts).collect();
    let attrs = vec![0u16; sorted.len()];

    let canon_stl = BinaryStl {
        header,
        declared_count: sorted.len() as u32,
        normals,
        vertices,
        attrs,
        trailer: Vec::new(),
    };
    Ok(canon_stl.to_bytes())
}

/// Helper to generate a clean watertight 2-element motorsport rear wing STL (closed mainplane
/// + independently adjustable closed flap), used for tests, fixtures, benchmarks, and Phase 1 exit criteria.
pub fn generate_parametric_wing_stl(
    span_mm: f32,
    chord_mm: f32,
    flap_aoa_deg: f32,
    span_segs: usize,
    chord_segs: usize,
    canonical: bool,
) -> Vec<u8> {
    let ny = span_segs.max(2);
    let y0 = -0.5 * span_mm;
    let dy = span_mm / (ny as f32);

    let mut tris: Vec<([f32; 3], [[f32; 3]; 3], u16)> = Vec::new();

    let mut push_extruded_element = |ring: &[[f32; 2]]| {
        let m = ring.len();
        for iy in 0..ny {
            let ya = y0 + (iy as f32) * dy;
            let yb = y0 + ((iy + 1) as f32) * dy;
            for ip in 0..m {
                let ip_next = (ip + 1) % m;
                let a0 = [ring[ip][0], ya, ring[ip][1]];
                let a1 = [ring[ip_next][0], ya, ring[ip_next][1]];
                let b0 = [ring[ip][0], yb, ring[ip][1]];
                let b1 = [ring[ip_next][0], yb, ring[ip_next][1]];

                for tri in [[a0, b0, a1], [a1, b0, b1]] {
                    let raw_v = [
                        [
                            tri[0][0].to_bits(),
                            tri[0][1].to_bits(),
                            tri[0][2].to_bits(),
                        ],
                        [
                            tri[1][0].to_bits(),
                            tri[1][1].to_bits(),
                            tri[1][2].to_bits(),
                        ],
                        [
                            tri[2][0].to_bits(),
                            tri[2][1].to_bits(),
                            tri[2][2].to_bits(),
                        ],
                    ];
                    let n = predict_cross_f32(raw_v);
                    tris.push((
                        [
                            f32::from_bits(n[0]),
                            f32::from_bits(n[1]),
                            f32::from_bits(n[2]),
                        ],
                        tri,
                        0,
                    ));
                }
            }
        }
        let cx: f32 = ring.iter().map(|p| p[0]).sum::<f32>() / (m as f32);
        let cz: f32 = ring.iter().map(|p| p[1]).sum::<f32>() / (m as f32);
        let cap_left = [cx, y0, cz];
        let cap_right = [cx, y0 + span_mm, cz];
        for ip in 0..m {
            let ip_next = (ip + 1) % m;
            let l0 = [ring[ip][0], y0, ring[ip][1]];
            let l1 = [ring[ip_next][0], y0, ring[ip_next][1]];
            let r0 = [ring[ip][0], y0 + span_mm, ring[ip][1]];
            let r1 = [ring[ip_next][0], y0 + span_mm, ring[ip_next][1]];
            for tri in [[cap_left, l0, l1], [cap_right, r1, r0]] {
                let raw_v = [
                    [
                        tri[0][0].to_bits(),
                        tri[0][1].to_bits(),
                        tri[0][2].to_bits(),
                    ],
                    [
                        tri[1][0].to_bits(),
                        tri[1][1].to_bits(),
                        tri[1][2].to_bits(),
                    ],
                    [
                        tri[2][0].to_bits(),
                        tri[2][1].to_bits(),
                        tri[2][2].to_bits(),
                    ],
                ];
                let n = predict_cross_f32(raw_v);
                tris.push((
                    [
                        f32::from_bits(n[0]),
                        f32::from_bits(n[1]),
                        f32::from_bits(n[2]),
                    ],
                    tri,
                    0,
                ));
            }
        }
    };

    let build_airfoil =
        |c_len: f32, x_off: f32, z_off: f32, aoa_deg: f32, s: usize| -> Vec<[f32; 2]> {
            let mut pts = Vec::with_capacity(2 * s);
            let aoa_rad = aoa_deg.to_radians();
            let cos_a = aoa_rad.cos();
            let sin_a = aoa_rad.sin();

            let sample = |xf: f32, upper: bool| -> [f32; 2] {
                let t = 0.12f32;
                let yt = 5.0
                    * t
                    * (0.2969 * xf.sqrt() - 0.1260 * xf - 0.3516 * xf.powi(2)
                        + 0.2843 * xf.powi(3)
                        - 0.1036 * xf.powi(4));
                let yc = 0.04 * (4.0 * xf * (1.0 - xf));
                let lx = xf * c_len;
                let lz = if upper {
                    (yc + yt) * c_len
                } else {
                    (yc - yt) * c_len
                };
                let rx = lx * cos_a - lz * sin_a;
                let rz = lx * sin_a + lz * cos_a;
                [x_off + rx, z_off + rz]
            };

            for i in 0..s {
                let theta = std::f32::consts::PI * (i as f32) / (s as f32);
                let xf = 0.5 * (1.0 - theta.cos());
                pts.push(sample(xf, true));
            }
            for i in 0..s {
                let theta = std::f32::consts::PI * (i as f32) / (s as f32);
                let xf = 0.5 * (1.0 + theta.cos());
                pts.push(sample(xf, false));
            }
            pts
        };

    // Element 1: Mainplane (unchanged when flap_aoa_deg changes; occupies x in [0, 0.72*chord], z ~ 250mm)
    let main_ring = build_airfoil(chord_mm * 0.72, 10.0, 250.0, 4.0, chord_segs.max(4));
    push_extruded_element(&main_ring);

    // Element 2: Adjustable Flap (occupies x > 0.72*chord, z ~ 340mm)
    let flap_ring = build_airfoil(
        chord_mm * 0.36,
        10.0 + chord_mm * 0.68,
        335.0,
        flap_aoa_deg,
        (chord_segs / 2).max(4),
    );
    push_extruded_element(&flap_ring);

    let raw = stl::build_binary_stl_from_tris("talos-parametric-wing", &tris, &[]);
    if canonical {
        canonicalize_stl_bytes(&raw).expect("canonicalize generated wing")
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cas::InMemoryChunkStore;
    use crate::mesh::diff::diff_mesh_layouts;
    use crate::mesh::normals::PREDICTOR_CROSS_F32;
    use crate::mesh::preview::decode_preview;
    use proptest::prelude::*;
    use rand::seq::SliceRandom;
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;
    use std::collections::HashMap;

    #[test]
    fn canonical_wing_has_trivial_aux_and_identity_ord_and_exact_roundtrip() {
        let bytes = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 40, 24, true);
        assert!(bytes.len() > SINGLE_CHUNK_THRESHOLD);

        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig::default();
        let out = encode_file(
            "cad/rear_wing.stl",
            ArtifactKind::CadStl,
            &bytes,
            &cfg,
            &store,
        )
        .unwrap();

        assert_eq!(out.fallback_reason, None);
        let LayoutBody::MeshCellsV1 {
            aux,
            ord,
            normals,
            cells,
            ..
        } = &out.layout.body
        else {
            panic!("expected mesh-cells-v1 layout");
        };
        assert_eq!(*aux, AuxStreamLayout::Trivial);
        assert_eq!(*ord, OrdStreamLayout::Identity);
        assert_eq!(normals.predictor, PREDICTOR_CROSS_F32);
        assert!(!cells.is_empty());

        let meta = out.semantic_meta.unwrap();
        assert!(meta.watertight, "parametric wing must be watertight");

        let restored = decode_layout(&out.layout, &store).unwrap();
        assert_eq!(restored, bytes);

        // Reduced-resolution UI preview decoder check
        let preview = decode_preview(&out.layout, &store, 400).unwrap();
        assert!(preview.decimated);
        assert!(preview.preview_triangle_count <= 400);
        assert!(preview.preview_triangle_count > 20);
        assert_eq!(preview.normals.len(), preview.positions.len());
    }

    #[test]
    fn shuffled_and_rotated_reexport_reuses_100pct_geom_chunks() {
        let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 45, 24, false);
        let mut stl_b = parse_binary_stl(&raw_a).unwrap();

        // Shuffle triangles, rotate vertex order, zero normals, alter header & attrs!
        let mut rng = ChaCha8Rng::seed_from_u64(0x5EED_1234);
        let mut perm: Vec<usize> = (0..stl_b.vertices.len()).collect();
        perm.shuffle(&mut rng);

        let mut new_verts = Vec::with_capacity(perm.len());
        let mut new_norms = Vec::with_capacity(perm.len());
        let mut new_attrs = Vec::with_capacity(perm.len());
        for (i, &p) in perm.iter().enumerate() {
            let v = stl_b.vertices[p];
            let rotated = match i % 3 {
                0 => v,
                1 => [v[1], v[2], v[0]],
                _ => [v[2], v[0], v[1]],
            };
            new_verts.push(rotated);
            new_norms.push([0, 0, 0]);
            new_attrs.push((i % 7) as u16);
        }
        stl_b.header[0] ^= 0x55;
        stl_b.vertices = new_verts;
        stl_b.normals = new_norms;
        stl_b.attrs = new_attrs;
        stl_b.trailer = b"re-exported-by-cad-v2".to_vec();
        let raw_b = stl_b.to_bytes();

        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig::default();
        let out_a = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
        let out_b = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

        assert_eq!(decode_layout(&out_a.layout, &store).unwrap(), raw_a);
        assert_eq!(decode_layout(&out_b.layout, &store).unwrap(), raw_b);

        let diff = diff_mesh_layouts(&out_a.layout, &out_b.layout, &store).unwrap();
        assert!(diff.geometry_identical);
        assert_eq!(diff.cells_decoded_a, 0);
        assert_eq!(diff.cells_decoded_b, 0);
        assert_eq!(diff.cell_reuse_ratio, 1.0);
        let pdelta = diff.presentation_delta.unwrap();
        assert!(pdelta.header_changed);
        assert!(pdelta.order_changed);
        assert!(pdelta.normals_or_attrs_changed);
    }

    #[test]
    fn flap_angle_change_reuses_geom_chunks_and_diff_matches_bruteforce() {
        // Test 1: Full-span flap AoA change on a ~144k-triangle 2-element wing (~7.2 MB binary STL).
        // Mainplane is 2/3 of the triangles; flap spans the entire width Y in [-600, +600].
        let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 400, 60, true);
        let raw_b = generate_parametric_wing_stl(1200.0, 350.0, 15.0, 400, 60, true);

        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig::default();
        let out_a = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
        let out_b = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

        let diff = diff_mesh_layouts(&out_a.layout, &out_b.layout, &store).unwrap();
        assert!(!diff.geometry_identical);
        assert!(
            diff.cell_reuse_ratio > 0.30,
            "expected >30% cell reuse on full-span flap AoA change, got {:.2}% ({}/{})",
            diff.cell_reuse_ratio * 100.0,
            diff.cells_reused,
            diff.cells_b
        );
        assert!(!diff.added.is_empty());
        assert_eq!(diff.added.len(), diff.removed.len());

        // Cross-check against brute-force multiset diff
        let stl_a = parse_binary_stl(&raw_a).unwrap();
        let stl_b = parse_binary_stl(&raw_b).unwrap();
        let sa = canonicalize_and_sort(&stl_a);
        let sb = canonicalize_and_sort(&stl_b);
        let mut counts: HashMap<[u128; 3], i64> = HashMap::new();
        for t in &sa {
            *counts.entry(t.keys).or_insert(0) -= 1;
        }
        for t in &sb {
            *counts.entry(t.keys).or_insert(0) += 1;
        }
        let bf_added: usize = counts
            .values()
            .filter(|&&v| v > 0)
            .map(|&v| v as usize)
            .sum();
        let bf_removed: usize = counts
            .values()
            .filter(|&&v| v < 0)
            .map(|&v| (-v) as usize)
            .sum();
        assert_eq!(diff.added.len(), bf_added);
        assert_eq!(diff.removed.len(), bf_removed);

        // Test 2: Localized edit (perturb 50 triangles near one wingtip) -> high cell reuse (>80%)!
        let mut stl_local = stl_a.clone();
        let mut edited = 0usize;
        for tri in &mut stl_local.vertices {
            let y0 = f32::from_bits(tri[0][1]);
            if y0 > 570.0 && edited < 50 {
                let z = f32::from_bits(tri[0][2]) + 2.5;
                tri[0][2] = z.to_bits();
                edited += 1;
            }
        }
        let raw_local = stl_local.to_bytes();
        let out_local =
            encode_file("wing.stl", ArtifactKind::CadStl, &raw_local, &cfg, &store).unwrap();
        let diff_local = diff_mesh_layouts(&out_a.layout, &out_local.layout, &store).unwrap();
        assert!(
            diff_local.cell_reuse_ratio > 0.80,
            "expected >80% cell reuse on localized wingtip edit, got {:.2}% ({}/{})",
            diff_local.cell_reuse_ratio * 100.0,
            diff_local.cells_reused,
            diff_local.cells_b
        );
    }

    #[test]
    fn forced_raw_respects_stl_inspection_budget() {
        let raw = generate_parametric_wing_stl(1000.0, 300.0, 10.0, 40, 20, true);
        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig {
            max_bytes: raw.len() - 1,
            enabled: false,
            ..MeshCodecConfig::default()
        };
        let out = encode_file("wing.stl", ArtifactKind::CadStl, &raw, &cfg, &store).unwrap();
        assert_eq!(out.fallback_reason, Some(FallbackReason::TooLarge));
        assert!(out.semantic_meta.is_none());
        assert_eq!(decode_layout(&out.layout, &store).unwrap(), raw);
    }

    #[test]
    fn forced_roundtrip_mismatch_falls_back_cleanly() {
        let raw = generate_parametric_wing_stl(1000.0, 300.0, 10.0, 40, 20, true);
        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig {
            force_roundtrip_mismatch: true,
            ..MeshCodecConfig::default()
        };
        let out = encode_file("wing.stl", ArtifactKind::CadStl, &raw, &cfg, &store).unwrap();
        assert_eq!(out.fallback_reason, Some(FallbackReason::RoundtripMismatch));
        assert_eq!(out.layout.encoding_name(), "raw-cdc");
        assert_eq!(decode_layout(&out.layout, &store).unwrap(), raw);
    }

    // ---- Property tests covering MESH_CODEC_PLAN.md §11.2 ----

    fn special_float_bits() -> impl Strategy<Value = u32> {
        prop_oneof![
            Just(0.0f32.to_bits()),
            Just((-0.0f32).to_bits()),
            Just(1.0f32.to_bits()),
            Just((-1.0f32).to_bits()),
            Just(f32::INFINITY.to_bits()),
            Just(f32::NEG_INFINITY.to_bits()),
            Just(0x7FC0_0001u32), // +NaN with payload
            Just(0xFFC0_1234u32), // -NaN with payload
            Just(0x0000_0001u32), // +subnormal
            Just(0x8000_0001u32), // -subnormal
            (-1000.0f32..1000.0f32).prop_map(f32::to_bits),
        ]
    }

    fn arb_binary_stl() -> impl Strategy<Value = BinaryStl> {
        (1usize..40, prop::collection::vec(any::<u8>(), 0..32)).prop_flat_map(|(n, trailer)| {
            let pool_len = (n / 2).max(3);
            (
                prop::array::uniform32(any::<u8>()),
                prop::collection::vec(
                    [
                        special_float_bits(),
                        special_float_bits(),
                        special_float_bits(),
                    ],
                    pool_len,
                ),
                prop::collection::vec((0..pool_len, 0..pool_len, 0..pool_len), n),
                prop::collection::vec(
                    [
                        special_float_bits(),
                        special_float_bits(),
                        special_float_bits(),
                    ],
                    n,
                ),
                prop::collection::vec(any::<u16>(), n),
                Just(trailer),
            )
                .prop_map(move |(hdr32, pool, tri_idx, norms, attrs, trailer)| {
                    let mut header = [0u8; STL_HEADER_LEN];
                    header[..32].copy_from_slice(&hdr32);
                    let vertices = tri_idx
                        .into_iter()
                        .map(|(a, b, c)| [pool[a], pool[b], pool[c]])
                        .collect();
                    BinaryStl {
                        header,
                        declared_count: n as u32,
                        normals: norms,
                        vertices,
                        attrs,
                        trailer,
                    }
                })
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn prop_byte_exact_roundtrip_and_determinism(stl in arb_binary_stl()) {
            let raw = stl.to_bytes();
            let store1 = InMemoryChunkStore::new();
            let store2 = InMemoryChunkStore::new();
            let cfg = MeshCodecConfig {
                enforce_min_size: false,
                enforce_size_gate: false,
                ..MeshCodecConfig::default()
            };
            let out1 = encode_binary_stl(&stl, &cfg, &store1).unwrap();
            let out2 = encode_binary_stl(&stl, &cfg, &store2).unwrap();

            prop_assert_eq!(out1.fallback_reason, None);
            prop_assert_eq!(&out1.layout, &out2.layout);

            let dec = decode_layout(&out1.layout, &store1).unwrap();
            prop_assert_eq!(dec, raw);
        }

        #[test]
        fn prop_order_rotation_and_presentation_invariance(stl in arb_binary_stl(), seed in any::<u64>()) {
            let mut stl2 = stl.clone();
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let mut perm: Vec<usize> = (0..stl2.vertices.len()).collect();
            perm.shuffle(&mut rng);

            let mut verts = Vec::with_capacity(perm.len());
            let mut norms = Vec::with_capacity(perm.len());
            let mut attrs = Vec::with_capacity(perm.len());
            for (i, &p) in perm.iter().enumerate() {
                let v = stl.vertices[p];
                verts.push(match i % 3 {
                    0 => v,
                    1 => [v[1], v[2], v[0]],
                    _ => [v[2], v[0], v[1]],
                });
                norms.push([0x1234_5678, 0, 0x8000_0000]);
                attrs.push(0xBEEF);
            }
            stl2.header[0] ^= 0xAA;
            stl2.vertices = verts;
            stl2.normals = norms;
            stl2.attrs = attrs;
            stl2.trailer.push(0x42);

            let store = InMemoryChunkStore::new();
            let cfg = MeshCodecConfig {
                enforce_min_size: false,
                enforce_size_gate: false,
                ..MeshCodecConfig::default()
            };
            let o1 = encode_binary_stl(&stl, &cfg, &store).unwrap();
            let o2 = encode_binary_stl(&stl2, &cfg, &store).unwrap();

            let (gh1, c1) = match &o1.layout.body {
                LayoutBody::MeshCellsV1 { geom_hash, cells, .. } => (*geom_hash, cells.clone()),
                _ => unreachable!(),
            };
            let (gh2, c2) = match &o2.layout.body {
                LayoutBody::MeshCellsV1 { geom_hash, cells, .. } => (*geom_hash, cells.clone()),
                _ => unreachable!(),
            };
            prop_assert_eq!(gh1, gh2);
            let h1: Vec<_> = c1.iter().map(|c| c.geom).collect();
            let h2: Vec<_> = c2.iter().map(|c| c.geom).collect();
            prop_assert_eq!(h1, h2);
        }

        #[test]
        fn prop_diff_exactness_matches_bruteforce(stl_a in arb_binary_stl(), stl_b in arb_binary_stl()) {
            let store = InMemoryChunkStore::new();
            let cfg = MeshCodecConfig {
                enforce_min_size: false,
                enforce_size_gate: false,
                ..MeshCodecConfig::default()
            };
            let oa = encode_binary_stl(&stl_a, &cfg, &store).unwrap();
            let ob = encode_binary_stl(&stl_b, &cfg, &store).unwrap();
            let diff = diff_mesh_layouts(&oa.layout, &ob.layout, &store).unwrap();

            let sa = canonicalize_and_sort(&stl_a);
            let sb = canonicalize_and_sort(&stl_b);
            let mut counts: HashMap<[u128; 3], i64> = HashMap::new();
            for t in &sa {
                *counts.entry(t.keys).or_insert(0) -= 1;
            }
            for t in &sb {
                *counts.entry(t.keys).or_insert(0) += 1;
            }
            let bf_added: usize = counts.values().filter(|&&v| v > 0).map(|&v| v as usize).sum();
            let bf_removed: usize = counts.values().filter(|&&v| v < 0).map(|&v| (-v) as usize).sum();
            prop_assert_eq!(diff.added.len(), bf_added);
            prop_assert_eq!(diff.removed.len(), bf_removed);
        }

        #[test]
        fn prop_geom_blob_uniqueness(stl in arb_binary_stl(), byte_pos in any::<usize>(), flip in 1u8..=255u8) {
            let sorted = canonicalize_and_sort(&stl);
            let enc = encode_cell_geom(&sorted).unwrap();
            let orig_dec = decode_cell_geom(&enc.bytes).unwrap();
            let orig_tris: Vec<[[u32; 3]; 3]> = orig_dec
                .triangles
                .iter()
                .map(|&[a, b, c]| [
                    orig_dec.vertices[a as usize],
                    orig_dec.vertices[b as usize],
                    orig_dec.vertices[c as usize],
                ])
                .collect();

            let mut mutated = enc.bytes.clone();
            let idx = byte_pos % mutated.len();
            mutated[idx] ^= flip;

            if let Ok(mut_dec) = decode_cell_geom(&mutated) {
                let mut_tris: Vec<[[u32; 3]; 3]> = mut_dec
                    .triangles
                    .iter()
                    .map(|&[a, b, c]| [
                        mut_dec.vertices[a as usize],
                        mut_dec.vertices[b as usize],
                        mut_dec.vertices[c as usize],
                    ])
                    .collect();
                prop_assert_ne!(
                    orig_tris,
                    mut_tris,
                    "mutated GEOM blob decoded to identical triangle set (violates uniqueness)"
                );
            }
        }
    }

    #[test]
    fn locality_replacing_k_triangles_changes_bounded_chunks() {
        // Multi-cell mesh (~80k triangles -> ~16-20 cells); perturb k=5 isolated triangles
        let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 260, 50, true);
        let stl_a = parse_binary_stl(&raw_a).unwrap();
        let mut stl_b = stl_a.clone();
        let k = 5usize;
        let stride = stl_b.vertices.len() / (k + 1);
        for j in 1..=k {
            let idx = j * stride;
            let z = f32::from_bits(stl_b.vertices[idx][0][2]) + 1.25;
            stl_b.vertices[idx][0][2] = z.to_bits();
        }
        let raw_b = stl_b.to_bytes();

        let store = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig::default();
        let oa = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
        let ob = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

        let diff = diff_mesh_layouts(&oa.layout, &ob.layout, &store).unwrap();
        // Each single edited triangle disturbs its cell and at most the next cell to resync (<= 2*k + 2)
        assert!(
            diff.cells_decoded_b <= 2 * k + 2,
            "locality bound exceeded: changed {} cells for k={k} edits (total {} cells)",
            diff.cells_decoded_b,
            diff.cells_b
        );
    }
}
