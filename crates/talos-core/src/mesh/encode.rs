use super::*;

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

    let ranked = ranked::rank(sink, &stl);
    match encode_binary_stl_inner(&stl, content_hash, bytes.len(), cfg, sink, ranked) {
        Ok(outcome) => Ok(outcome),
        Err(err @ TalosError::MeshCodec(_)) => {
            warn!("mesh-cells-v1 encoder error on {rel_path}, falling back to raw-cdc: {err}");
            let meta = compute_semantic_meta_from_stl(&stl);
            fallback_raw(FallbackReason::EncoderError, Some(meta))
        }
        Err(err) => Err(err),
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
    encode_binary_stl_inner(stl, content_hash, raw.len(), cfg, sink, None)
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
    ranked: Option<(Vec<canon::CanonicalTriangle>, ranked::Ranks)>,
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

    let (sorted, ranks) = match ranked {
        Some((sorted, ranks)) => (sorted, Some(ranks)),
        None => (canonicalize_and_sort(stl), None),
    };
    let geom_hash = compute_geom_hash(&sorted);
    let predictor = choose_best_predictor(stl);
    let semantic_meta = compute_semantic_meta_from_canonical(&sorted);

    let cell_ranges = segment_into_cells(&sorted);

    let bundles: Result<Vec<EncodedCellBundle>> = cell_ranges
        .par_iter()
        .map_init(
            || ranks.as_ref().map(|r| (r, r.bitmap())),
            |local, range| {
                let cell_tris = &sorted[range.clone()];
                let geom = match local {
                    Some((ranks, bitmap)) => bitmap.cell(ranks, range.clone()),
                    None => encode_cell_geom(cell_tris)?,
                };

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
            },
        )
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
