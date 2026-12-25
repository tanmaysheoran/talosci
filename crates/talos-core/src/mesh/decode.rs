use super::*;
use crate::streams;

/// Byte-exact decoder for any `Layout`, verifying `content_hash`.
pub fn decode_layout<S: ChunkSource + ?Sized>(layout: &Layout, source: &S) -> Result<Vec<u8>> {
    let bytes = match &layout.body {
        LayoutBody::RawCdc { chunks } => source.get_stream(chunks)?,
        LayoutBody::PolyMeshDeltaV1 { .. } => {
            return PolyMeshDecoder::default().decode_bytes(layout, source);
        }
        LayoutBody::UgridV1 { .. } => return ugrid::decode_bytes(layout, source),
        LayoutBody::AdaptiveStreamsV1 { .. } => return streams::decode_bytes(layout, source),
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
        LayoutBody::AdaptiveStreamsV1 { .. } => streams::decode_file(layout, source, dest_path),
        LayoutBody::MeshCellsV1 { .. } => {
            let bytes = decode_layout(layout, source)?;
            atomic_write(dest_path, &bytes)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn decode_from_memory_blobs(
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
