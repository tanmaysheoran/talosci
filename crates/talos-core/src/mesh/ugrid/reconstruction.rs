use super::*;

/// Check that the counts, file length and every chunk range agree exactly.
pub(crate) fn validate(layout: &Layout) -> Result<(UgridHeader, &[ChunkRef])> {
    let LayoutBody::UgridV1 { grid, chunks } = &layout.body else {
        return Err(bad("expected a ugrid-v1 layout"));
    };
    if layout.obj_type != "layout"
        || layout.schema_version != 1
        || grid.file_len() != Some(layout.size_bytes)
    {
        return Err(bad("invalid ugrid-v1 layout header"));
    }
    let mut remaining = chunks.iter();
    for block in grid.blocks() {
        if !remaining
            .next()
            .is_some_and(|chunk| chunk.offset == block.offset && chunk.size == block.len as u64)
        {
            return Err(bad("invalid ugrid-v1 chunk range"));
        }
    }
    if remaining.next().is_some() {
        return Err(bad("unassigned ugrid-v1 chunks"));
    }
    Ok((*grid, chunks.as_slice()))
}

/// Stream the original bytes to `out`. The content hash is only known to match once
/// this returns, so callers must not publish partial output. That check also rejects
/// a wrong block from the GPU plugin.
pub(crate) fn decode_to<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    out: &mut impl Write,
) -> Result<()> {
    let (header, chunks) = validate(layout)?;
    let blocks: Vec<Block> = header.blocks().collect();
    let mut hasher = blake3::Hasher::new();
    let head = header.to_bytes();
    hasher.update(&head);
    out.write_all(&head)?;
    for (blocks, chunks) in blocks.chunks(batch_len()).zip(chunks.chunks(batch_len())) {
        let decoded = blocks
            .par_iter()
            .zip(chunks)
            .map(|(block, chunk)| block.restore(header, source, chunk))
            .collect::<Result<Vec<_>>>()?;
        for raw in decoded {
            hasher.update(&raw);
            out.write_all(&raw)?;
        }
    }
    let actual = Hash(*hasher.finalize().as_bytes());
    if actual != layout.content_hash {
        return Err(TalosError::ContentHashMismatch {
            expected: layout.content_hash.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(())
}

pub(in crate::mesh) fn decode_bytes<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
) -> Result<Vec<u8>> {
    validate(layout)?;
    let mut bytes = Vec::new();
    usize::try_from(layout.size_bytes)
        .ok()
        .and_then(|size| bytes.try_reserve_exact(size).ok())
        .ok_or_else(|| bad("UGRID file is too large to decode in memory"))?;
    decode_to(layout, source, &mut bytes)?;
    Ok(bytes)
}

/// Publish through a synced temporary sibling; an error leaves `dest` untouched.
pub(in crate::mesh) fn decode_file<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    dest: &Path,
) -> Result<()> {
    crate::cas::polymesh_delta::write_atomic(dest, |tmp| decode_to(layout, source, tmp))
}

/// Finite boundary triangles, with each quad split in two. Volume blocks are never
/// read, and points are visited one block at a time.
pub(in crate::mesh) fn boundary_triangles<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
) -> Result<Vec<[[f32; 3]; 3]>> {
    let (header, chunks) = validate(layout)?;
    let count = u64::from(header.triangles) + 2 * u64::from(header.quads);
    if count > MAX_PREVIEW_TRIANGLES {
        return Err(bad(format!(
            "UGRID preview supports at most {MAX_PREVIEW_TRIANGLES} boundary triangles, found {count}"
        )));
    }
    let mut faces: Vec<[u32; 3]> = Vec::with_capacity(count as usize);
    for (block, chunk) in header.blocks().zip(chunks) {
        if !matches!(block.kind, Kind::Triangles | Kind::Quads) {
            continue;
        }
        for face in block.load(header, source, chunk)?.chunks_exact(block.width) {
            let label = |i: usize| header.byte_order.read(&face[i * 4..][..4]);
            faces.push([label(0), label(1), label(2)]);
            if block.kind == Kind::Quads {
                faces.push([label(0), label(2), label(3)]);
            }
        }
    }

    let mut labels: Vec<u32> = faces.iter().flatten().copied().collect();
    labels.sort_unstable();
    labels.dedup();
    if labels.first() == Some(&0) || labels.last().is_some_and(|&last| last > header.points) {
        return Err(bad("UGRID boundary references a missing point"));
    }
    let mut positions = Vec::with_capacity(labels.len());
    let mut remaining = labels.as_slice();
    for (block, chunk) in header.blocks().zip(chunks) {
        if block.kind != Kind::Points || remaining.is_empty() {
            break;
        }
        let end = block.first_row + (block.len / block.width) as u64;
        let (wanted, rest) =
            remaining.split_at(remaining.partition_point(|&label| u64::from(label) <= end));
        remaining = rest;
        if wanted.is_empty() {
            continue;
        }
        let raw = block.load(header, source, chunk)?;
        positions.extend(wanted.iter().map(|&label| {
            let row = (u64::from(label) - 1 - block.first_row) as usize;
            header.position(&raw[row * block.width..][..block.width])
        }));
    }

    let position = |label: u32| {
        let index = labels.binary_search(&label).expect("label was collected");
        positions[index]
    };
    let triangles: Vec<_> = faces
        .into_iter()
        .map(|face| face.map(position))
        .filter(|triangle| triangle.iter().flatten().all(|value| value.is_finite()))
        .collect();
    if triangles.is_empty() {
        return Err(bad("UGRID has no boundary faces to preview"));
    }
    Ok(triangles)
}
