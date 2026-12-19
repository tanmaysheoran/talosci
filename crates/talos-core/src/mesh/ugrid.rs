//! `ugrid-v1`: lossless storage for binary AFLR3 UGRID volume meshes.
//!
//! The file is seven `u32` counts followed by fixed-width sections. Each section is
//! cut into blocks of at most 1 MiB, and every block is one CAS chunk of the same
//! length, so chunk ranges follow from the counts alone. Coordinates are byte
//! shuffled as raw bits. Connectivity and boundary tags are first replaced by
//! wrapping differences from the previous record, starting from zero in each block.
//! The block size is part of the format.
//!
//! An opt-in GPU plugin (`cuda`) may run the block transforms, but it must match the
//! CPU byte for byte. On add, its encoded blocks are used only after the CPU has checked
//! their labels and decoded them back to the input. Restore keeps checking the content
//! hash before anything is published.

mod cuda;

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

use rayon::prelude::*;

use crate::cas::chunker::chunk_iter;
use crate::cas::store::{compressed_frame_len, raw_frame_len};
use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSink, ChunkSource, Hash, Layout, LayoutBody,
    UgridByteOrder, UgridHeader, UgridPrecision, SINGLE_CHUNK_THRESHOLD,
};
use crate::error::{Result, TalosError};
use crate::mesh::{FallbackReason, MeshCodecConfig};
use cuda::Op;

const HEADER_LEN: usize = 28;
const BLOCK_BYTES: usize = 1 << 20;
const MAX_PREVIEW_TRIANGLES: u64 = 5_000_000;

static VARIANTS: [(UgridByteOrder, UgridPrecision); 4] = [
    (UgridByteOrder::Big, UgridPrecision::F64),
    (UgridByteOrder::Little, UgridPrecision::F64),
    (UgridByteOrder::Big, UgridPrecision::F32),
    (UgridByteOrder::Little, UgridPrecision::F32),
];

fn bad(message: impl Into<String>) -> TalosError {
    TalosError::MeshCodec(message.into())
}

/// Blocks held in memory at once by ordered passes.
fn batch_len() -> usize {
    rayon::current_num_threads().min(4)
}

pub(crate) fn is_ugrid_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ugrid"))
}

/// Variants allowed by the file name. Other AFLR3 format tags, such as the Fortran
/// record formats `r8` and `lr8`, are unsupported rather than guessed at.
fn named_variants(path: &str) -> &'static [(UgridByteOrder, UgridPrecision)] {
    let name = path.to_ascii_lowercase();
    let stem = name.strip_suffix(".ugrid").unwrap_or(&name);
    let stem = stem.rsplit('/').next().unwrap_or(stem);
    let tag = stem.rsplit_once('.').map_or("", |(_, tag)| tag);
    match tag {
        "b8" => &VARIANTS[..1],
        "lb8" => &VARIANTS[1..2],
        "b4" => &VARIANTS[2..3],
        "lb4" => &VARIANTS[3..],
        _ => match tag.strip_prefix('l').unwrap_or(tag).as_bytes() {
            [b'b' | b'r', digit, ..] if digit.is_ascii_digit() => &[],
            _ => &VARIANTS,
        },
    }
}

fn detect(path: &str, bytes: &[u8]) -> Option<UgridHeader> {
    let mut fits = named_variants(path)
        .iter()
        .filter_map(|&(order, precision)| UgridHeader::parse(bytes, order, precision));
    let header = fits.next()?;
    fits.next().is_none().then_some(header)
}

/// Whether the counts and exact length fit any supported variant.
pub(super) fn looks_like_ugrid(bytes: &[u8]) -> bool {
    VARIANTS
        .iter()
        .any(|&(order, precision)| UgridHeader::parse(bytes, order, precision).is_some())
}

impl UgridByteOrder {
    fn read(self, word: &[u8]) -> u32 {
        let word = word.try_into().expect("four-byte word");
        match self {
            Self::Big => u32::from_be_bytes(word),
            Self::Little => u32::from_le_bytes(word),
        }
    }

    fn write(self, value: u32) -> [u8; 4] {
        match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Points,
    Triangles,
    Quads,
    Tags,
    Volume,
}

impl UgridHeader {
    /// Accept `bytes` only if the counts are valid and account for every byte.
    fn parse(bytes: &[u8], byte_order: UgridByteOrder, precision: UgridPrecision) -> Option<Self> {
        let head = bytes.get(..HEADER_LEN)?;
        let [points, triangles, quads, tetrahedra, pyramids, prisms, hexahedra] =
            std::array::from_fn(|i| byte_order.read(&head[i * 4..][..4]));
        let header = Self {
            byte_order,
            precision,
            points,
            triangles,
            quads,
            tetrahedra,
            pyramids,
            prisms,
            hexahedra,
        };
        (header.file_len()? == bytes.len() as u64).then_some(header)
    }

    fn counts(self) -> [u32; 7] {
        [
            self.points,
            self.triangles,
            self.quads,
            self.tetrahedra,
            self.pyramids,
            self.prisms,
            self.hexahedra,
        ]
    }

    fn to_bytes(self) -> Vec<u8> {
        self.counts()
            .into_iter()
            .flat_map(|count| self.byte_order.write(count))
            .collect()
    }

    /// `(kind, record bytes, records)` in file order.
    fn sections(self) -> [(Kind, usize, u64); 8] {
        let point_bytes = match self.precision {
            UgridPrecision::F32 => 12,
            UgridPrecision::F64 => 24,
        };
        let [points, triangles, quads, tetrahedra, pyramids, prisms, hexahedra] =
            self.counts().map(u64::from);
        [
            (Kind::Points, point_bytes, points),
            (Kind::Triangles, 12, triangles),
            (Kind::Quads, 16, quads),
            (Kind::Tags, 4, triangles + quads),
            (Kind::Volume, 16, tetrahedra),
            (Kind::Volume, 20, pyramids),
            (Kind::Volume, 24, prisms),
            (Kind::Volume, 32, hexahedra),
        ]
    }

    /// Exact file length, or `None` for counts AFLR3's signed integers cannot hold.
    fn file_len(self) -> Option<u64> {
        if self.points == 0 || self.counts().iter().any(|&n| n > i32::MAX as u32) {
            return None;
        }
        self.sections()
            .into_iter()
            .try_fold(HEADER_LEN as u64, |len, (_, width, rows)| {
                len.checked_add(rows.checked_mul(width as u64)?)
            })
    }

    /// Payload blocks in file order. Call only once `file_len` has accepted the counts.
    fn blocks(self) -> impl Iterator<Item = Block> {
        let mut section_start = 0u64;
        self.sections()
            .into_iter()
            .flat_map(move |(kind, width, rows)| {
                let start = section_start;
                section_start += rows * width as u64;
                let block_rows = BLOCK_BYTES / width;
                (0..rows).step_by(block_rows).map(move |first_row| Block {
                    kind,
                    width,
                    first_row,
                    offset: start + first_row * width as u64,
                    len: (rows - first_row).min(block_rows as u64) as usize * width,
                })
            })
    }

    fn position(self, row: &[u8]) -> [f32; 3] {
        std::array::from_fn(|axis| match self.precision {
            UgridPrecision::F32 => f32::from_bits(self.byte_order.read(&row[axis * 4..][..4])),
            UgridPrecision::F64 => {
                let word = row[axis * 8..][..8].try_into().expect("eight-byte word");
                let value = match self.byte_order {
                    UgridByteOrder::Big => f64::from_be_bytes(word),
                    UgridByteOrder::Little => f64::from_le_bytes(word),
                };
                value as f32
            }
        })
    }
}

/// A run of whole records from one section. `offset` excludes the file header.
#[derive(Clone, Copy)]
struct Block {
    kind: Kind,
    width: usize,
    first_row: u64,
    offset: u64,
    len: usize,
}

impl Block {
    fn raw(self, payload: &[u8]) -> &[u8] {
        &payload[self.offset as usize..][..self.len]
    }

    /// `None` if a vertex reference is outside the one-based point range.
    fn encode(self, header: UgridHeader, raw: &[u8]) -> Option<Vec<u8>> {
        if self.kind == Kind::Points {
            return Some(shuffle(raw, self.width));
        }
        let mut deltas = raw.to_vec();
        let mut previous = [0u32; 8];
        for row in deltas.chunks_exact_mut(self.width) {
            for (word, previous) in row.chunks_exact_mut(4).zip(&mut previous) {
                let value = header.byte_order.read(word);
                if self.kind != Kind::Tags && !(1..=header.points).contains(&value) {
                    return None;
                }
                word.copy_from_slice(&value.wrapping_sub(*previous).to_le_bytes());
                *previous = value;
            }
        }
        Some(shuffle(&deltas, self.width))
    }

    /// The vertex reference check of `encode`, without encoding.
    fn labels_in_range(self, header: UgridHeader, raw: &[u8]) -> bool {
        matches!(self.kind, Kind::Points | Kind::Tags)
            || raw
                .chunks_exact(4)
                .all(|word| (1..=header.points).contains(&header.byte_order.read(word)))
    }

    /// Encode `raw` and decode it back on the CPU. GPU output is used only if it passes
    /// that check and the CPU label check; otherwise the block is encoded here.
    fn encode_verified(
        self,
        header: UgridHeader,
        raw: &[u8],
        gpu: Option<bool>,
    ) -> std::result::Result<Vec<u8>, FallbackReason> {
        let decodes_to_raw = |encoded: &[u8]| self.decode(header, encoded) == raw;
        let gpu = cuda::run(gpu, Op::Encode, header, self, raw, |encoded| {
            self.labels_in_range(header, raw) && decodes_to_raw(encoded)
        });
        if let Some(encoded) = gpu {
            return Ok(encoded);
        }
        let encoded = self.encode(header, raw).ok_or(FallbackReason::NotUgrid)?;
        if !decodes_to_raw(&encoded) {
            return Err(FallbackReason::RoundtripMismatch);
        }
        Ok(encoded)
    }

    /// Encode `raw` again, or `None` if it no longer encodes to `expected`. Bytes with
    /// the hash `encode_verified` priced need no further check, from the GPU or not.
    fn encode_matching(
        self,
        header: UgridHeader,
        raw: &[u8],
        expected: Hash,
        gpu: Option<bool>,
    ) -> Option<Vec<u8>> {
        let matches = |encoded: &[u8]| Hash::of_bytes(encoded) == expected;
        cuda::run(gpu, Op::Encode, header, self, raw, matches)
            .or_else(|| self.encode(header, raw).filter(|encoded| matches(encoded)))
    }

    fn decode(self, header: UgridHeader, encoded: &[u8]) -> Vec<u8> {
        let mut raw = unshuffle(encoded, self.width);
        if self.kind != Kind::Points {
            let mut previous = [0u32; 8];
            for row in raw.chunks_exact_mut(self.width) {
                for (word, previous) in row.chunks_exact_mut(4).zip(&mut previous) {
                    *previous = UgridByteOrder::Little.read(word).wrapping_add(*previous);
                    word.copy_from_slice(&header.byte_order.write(*previous));
                }
            }
        }
        raw
    }

    /// The stored encoded block, which must have this block's length.
    fn fetch<S: ChunkSource + ?Sized>(self, source: &S, chunk: &ChunkRef) -> Result<Vec<u8>> {
        let encoded = source.get(&chunk.hash)?;
        if encoded.len() != self.len {
            return Err(TalosError::ChunkCorrupted {
                expected: format!("{} bytes ({})", self.len, chunk.hash),
                actual: format!("{} bytes", encoded.len()),
            });
        }
        Ok(encoded)
    }

    /// Decode a stored block on the CPU, for readers with no content hash to check.
    fn load<S: ChunkSource + ?Sized>(
        self,
        header: UgridHeader,
        source: &S,
        chunk: &ChunkRef,
    ) -> Result<Vec<u8>> {
        Ok(self.decode(header, &self.fetch(source, chunk)?))
    }

    /// Decode a stored block, on the GPU if enabled. Only for `decode_to`, whose content
    /// hash check is what rejects a wrong GPU result.
    fn restore<S: ChunkSource + ?Sized>(
        self,
        header: UgridHeader,
        source: &S,
        chunk: &ChunkRef,
    ) -> Result<Vec<u8>> {
        let encoded = self.fetch(source, chunk)?;
        Ok(cuda::run(
            source.gpu_preference(),
            Op::Decode,
            header,
            self,
            &encoded,
            |_| true,
        )
        .unwrap_or_else(|| self.decode(header, &encoded)))
    }
}

fn shuffle(rows: &[u8], width: usize) -> Vec<u8> {
    let mut planes = vec![0; rows.len()];
    for (lane, plane) in planes.chunks_exact_mut(rows.len() / width).enumerate() {
        for (byte, row) in plane.iter_mut().zip(rows.chunks_exact(width)) {
            *byte = row[lane];
        }
    }
    planes
}

fn unshuffle(planes: &[u8], width: usize) -> Vec<u8> {
    let mut rows = vec![0; planes.len()];
    for (lane, plane) in planes.chunks_exact(planes.len() / width).enumerate() {
        for (byte, row) in plane.iter().zip(rows.chunks_exact_mut(width)) {
            row[lane] = *byte;
        }
    }
    rows
}

/// New framed CAS bytes, counting each distinct chunk once.
#[derive(Default)]
struct Cost {
    bytes: u64,
    chunks: Vec<ChunkRef>,
    seen: HashSet<Hash>,
}

impl Cost {
    fn extend(&mut self, priced: Vec<(ChunkRef, u64)>) {
        for (chunk, bytes) in priced {
            if self.seen.insert(chunk.hash) {
                self.bytes += bytes;
            }
            self.chunks.push(chunk);
        }
    }
}

fn price<S: ChunkSource + ?Sized>(store: &S, bytes: &[u8], offset: u64) -> (ChunkRef, u64) {
    let hash = Hash::of_bytes(bytes);
    let cost = if store.exists(&hash) {
        0
    } else {
        compressed_frame_len(bytes).unwrap_or_else(|| raw_frame_len(bytes))
    };
    let size = bytes.len() as u64;
    (ChunkRef { hash, offset, size }, cost)
}

/// Whether raw-cdc storage would cost strictly more than `limit`, stopping once known.
fn raw_exceeds<S: ChunkSource + ?Sized>(
    store: &S,
    content_hash: Hash,
    bytes: &[u8],
    limit: u64,
) -> Result<bool> {
    let mut cost = Cost::default();
    let mut slices = chunk_iter(bytes);
    while cost.bytes <= limit {
        let batch: Vec<_> = slices.by_ref().take(batch_len()).collect();
        if batch.is_empty() {
            let layout = Layout::raw_cdc(content_hash, bytes.len() as u64, cost.chunks);
            let layout_bytes = serialize_canonical(&layout)?.1.len() as u64;
            return Ok(cost.bytes + layout_bytes > limit);
        }
        cost.extend(
            batch
                .par_iter()
                .map(|s| price(store, &bytes[s.offset..][..s.length], s.offset as u64))
                .collect(),
        );
    }
    Ok(true)
}

/// Encode a mapped file, or give the reason to store it raw. Nothing is written until
/// every block has been decoded back to its input on the CPU and the size gate has
/// passed. Blocks are then encoded again and must match the hashes priced, so neither
/// pass retains encoded data.
pub(super) fn encode<S: ChunkSink + ChunkSource + ?Sized>(
    path: &str,
    bytes: &[u8],
    content_hash: Hash,
    cfg: &MeshCodecConfig,
    store: &S,
) -> Result<std::result::Result<Layout, FallbackReason>> {
    if !cfg.enabled {
        return Ok(Err(FallbackReason::CodecDisabled));
    }
    if bytes.len() > cfg.max_bytes {
        return Ok(Err(FallbackReason::TooLarge));
    }
    if cfg.enforce_min_size && bytes.len() <= SINGLE_CHUNK_THRESHOLD {
        return Ok(Err(FallbackReason::TooSmall));
    }
    let Some(header) = detect(path, bytes) else {
        return Ok(Err(FallbackReason::NotUgrid));
    };
    let (head, payload) = bytes.split_at(HEADER_LEN);
    if cfg.force_roundtrip_mismatch || header.to_bytes() != head {
        return Ok(Err(FallbackReason::RoundtripMismatch));
    }

    let blocks: Vec<Block> = header.blocks().collect();
    let mut cost = Cost::default();
    for batch in blocks.chunks(batch_len()) {
        let verified = batch
            .par_iter()
            .map(|block| {
                let encoded =
                    block.encode_verified(header, block.raw(payload), store.gpu_preference())?;
                Ok(price(store, &encoded, block.offset))
            })
            .collect::<std::result::Result<Vec<_>, FallbackReason>>();
        match verified {
            Ok(priced) => cost.extend(priced),
            Err(reason) => return Ok(Err(reason)),
        }
    }

    let layout = Layout::ugrid_v1(content_hash, bytes.len() as u64, header, cost.chunks);
    let (_, chunks) = validate(&layout)?;
    if cfg.enforce_size_gate {
        let limit = cost.bytes + serialize_canonical(&layout)?.1.len() as u64;
        if !raw_exceeds(store, content_hash, bytes, limit)? {
            return Ok(Err(FallbackReason::NoSizeGain));
        }
    }

    for (batch, refs) in blocks.chunks(batch_len()).zip(chunks.chunks(batch_len())) {
        batch
            .par_iter()
            .zip(refs)
            .try_for_each(|(block, chunk)| -> Result<()> {
                let encoded = block
                    .encode_matching(
                        header,
                        block.raw(payload),
                        chunk.hash,
                        store.gpu_preference(),
                    )
                    .ok_or_else(|| bad("UGRID file changed while it was being stored"))?;
                if store.exists(&chunk.hash) {
                    if store.get(&chunk.hash)? != encoded {
                        return Err(bad("reused UGRID block differs from input"));
                    }
                } else if store.put(&encoded)?.hash != chunk.hash {
                    return Err(bad("unexpected stored UGRID block hash"));
                }
                Ok(())
            })?;
    }
    Ok(Ok(layout))
}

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

pub(super) fn decode_bytes<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
) -> Result<Vec<u8>> {
    // One validated chunk reference backs each MiB reserved here.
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
pub(super) fn decode_file<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    dest: &Path,
) -> Result<()> {
    crate::cas::polymesh_delta::write_atomic(dest, |tmp| decode_to(layout, source, tmp))
}

/// Finite boundary triangles, with each quad split in two. Volume blocks are never
/// read, and points are visited one block at a time.
pub(super) fn boundary_triangles<S: ChunkSource + ?Sized>(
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

#[cfg(test)]
mod tests {
    use super::*;

    /// GPU encodings are accepted only with this check, so it must agree with `encode`.
    #[test]
    fn label_check_matches_cpu_encoder() {
        let header = UgridHeader {
            byte_order: UgridByteOrder::Big,
            precision: UgridPrecision::F32,
            points: 3,
            triangles: 1,
            quads: 0,
            tetrahedra: 0,
            pyramids: 0,
            prisms: 0,
            hexahedra: 0,
        };
        for (kind, width) in [(Kind::Triangles, 12), (Kind::Tags, 4)] {
            let block = Block {
                kind,
                width,
                first_row: 0,
                offset: 0,
                len: 12,
            };
            for labels in [[1, 2, 3], [3, 3, 1], [0, 1, 2], [1, 2, 4], [1, u32::MAX, 2]] {
                let raw: Vec<u8> = labels
                    .iter()
                    .flat_map(|&label| header.byte_order.write(label))
                    .collect();
                assert_eq!(
                    block.labels_in_range(header, &raw),
                    block.encode(header, &raw).is_some(),
                    "width {width}, labels {labels:?}",
                );
            }
        }
    }
}
