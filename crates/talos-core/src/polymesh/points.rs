//! Versioned, lossless binary OpenFOAM point deltas and reciprocal vertex pairing.
//!
//! Inputs must remain unchanged while mapped. The patch stores a predictor label
//! and lossless residual per target point; the topology pairing is a separate
//! output and is never needed for decode.
//!
//! An opt-in GPU plugin (`cuda`) may run the nearest searches and the residual
//! transforms. The CPU checks each answer before using it and otherwise does that
//! block itself, so the patch and pairing bytes do not depend on the plugin.

mod block;
mod cuda;
mod search;

use super::foam::{mmap, points_payload};
use super::HashIo;
use cuda::{Found, Gpu};
use memmap2::MmapMut;
use rayon::prelude::*;
use search::{squared, Bounds, Points, Tree, NONE, WIDTH};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

// Version 1: base size/hash, target size/hash, point count and prefix size;
// raw prefix, framed coordinate blocks, raw suffix, BLAKE3 of all preceding bytes.
const MAGIC: &[u8; 8] = b"TLSPNT01";
const BLOCK: usize = 262_144;
const BUFFER: usize = 1 << 20;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn output_path(path: &Path) -> io::Result<PathBuf> {
    match path.symlink_metadata() {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "output exists",
            ))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| invalid("output has no filename"))?;
    Ok(parent.canonicalize()?.join(name))
}

fn open_payload<'a>(map: &'a [u8], path: &Path) -> io::Result<Points<'a>> {
    let payload = points_payload(map, path)?;
    if payload.len() % WIDTH != 0 || payload.len() / WIDTH > NONE as usize {
        return Err(invalid("unsupported points payload dimensions"));
    }
    Ok(Points(payload))
}

fn map_points(path: &Path) -> io::Result<memmap2::Mmap> {
    if !path.metadata()?.is_file() {
        return Err(invalid("points input is not a regular file"));
    }
    mmap(path)
}

fn batch_blocks() -> usize {
    rayon::current_num_threads().clamp(1, 8)
}

fn read<const N: usize>(source: &mut impl Read) -> io::Result<[u8; N]> {
    let mut data = [0u8; N];
    source.read_exact(&mut data)?;
    Ok(data)
}

fn put_frame(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(bytes)
}

fn frame(patch: &mut impl Read, expected: usize) -> io::Result<Vec<u8>> {
    let length = u32::from_le_bytes(read(patch)?) as usize;
    if length == 0 || length > zstd::zstd_safe::compress_bound(expected) {
        return Err(invalid("invalid points frame length"));
    }
    let mut compressed = vec![0u8; length];
    patch.read_exact(&mut compressed)?;
    Ok(compressed)
}

fn decompress(
    decompressor: &mut zstd::bulk::Decompressor<'_>,
    compressed: &[u8],
    expected: usize,
) -> io::Result<Vec<u8>> {
    let data = decompressor.decompress(compressed, expected)?;
    if data.len() != expected {
        return Err(invalid("invalid decompressed points frame length"));
    }
    Ok(data)
}

fn copy_exact(from: &mut impl Read, to: &mut impl Write, size: u64) -> io::Result<()> {
    if io::copy(&mut from.take(size), to)? != size {
        return Err(invalid("truncated points metadata"));
    }
    Ok(())
}

fn map_get(data: &[u8], label: usize) -> u32 {
    u32::from_le_bytes(data[label * 4..][..4].try_into().unwrap())
}

fn map_set(data: &mut [u8], label: usize, value: u32) {
    data[label * 4..][..4].copy_from_slice(&value.to_le_bytes());
}

fn empty_label_map(file: &mut File, count: usize) -> io::Result<Option<MmapMut>> {
    if count == 0 {
        return Ok(None);
    }
    // Write sentinels before mapping, so a full scratch filesystem yields an I/O
    // error rather than a signal from storing into an unallocated mapping.
    let unpaired = [0xff; 64 * 1024];
    let mut remaining = count
        .checked_mul(4)
        .ok_or_else(|| invalid("label map too large"))?;
    while remaining != 0 {
        let n = remaining.min(unpaired.len());
        file.write_all(&unpaired[..n])?;
        remaining -= n;
    }
    // SAFETY: The caller exclusively owns this new temporary file and never truncates it.
    Ok(Some(unsafe { MmapMut::map_mut(&*file)? }))
}

/// Encode a lossless points patch and a raw LE u32 target-to-base reciprocal map.
/// Existing outputs are never overwritten. The scratch directory must exist and
/// have space for one temporary base-label array.
pub fn encode(
    base: &Path,
    target: &Path,
    patch: &Path,
    pairing: &Path,
    scratch: &Path,
) -> io::Result<()> {
    encode_patch(base, target, patch, Some(pairing), scratch, None)
}

/// As [`encode`], but without the reverse search and pairing file when no
/// topology patch will need them. The patch bytes are the same either way.
pub(crate) fn encode_patch(
    base: &Path,
    target: &Path,
    patch: &Path,
    pairing: Option<&Path>,
    scratch: &Path,
    preference: Option<bool>,
) -> io::Result<()> {
    let mut timing = super::profile::Timer::start();
    let patch = output_path(patch)?;
    let pairing = pairing.map(output_path).transpose()?;
    if pairing.as_ref() == Some(&patch) {
        return Err(invalid("patch and pairing paths must differ"));
    }
    let mut patch_file = NamedTempFile::new_in(patch.parent().unwrap())?;
    let mut pairing_file = pairing
        .as_ref()
        .map(|path| NamedTempFile::new_in(path.parent().unwrap()))
        .transpose()?;
    let mut candidate_file = pairing
        .as_ref()
        .map(|_| tempfile::tempfile_in(scratch))
        .transpose()?;
    let base_map = map_points(base)?;
    let target_map = map_points(target)?;
    let base_points = open_payload(&base_map, base)?;
    let target_points = open_payload(&target_map, target)?;
    let base_bounds = base_points.bounds()?;
    let target_bounds = target_points.bounds()?;
    let prefix = target_points.0.as_ptr() as usize - target_map.as_ptr() as usize;
    let suffix = prefix + target_points.0.len();
    let mut candidates = match &mut candidate_file {
        Some(file) => empty_label_map(file, base_points.len())?,
        None => None,
    };
    let batch = BLOCK * batch_blocks();

    let mut out = HashIo::new(BufWriter::with_capacity(BUFFER, patch_file.as_file_mut()));
    out.write_all(MAGIC)?;
    out.write_all(&(base_map.len() as u64).to_le_bytes())?;
    out.write_all(blake3::hash(&base_map).as_bytes())?;
    out.write_all(&(target_map.len() as u64).to_le_bytes())?;
    out.write_all(blake3::hash(&target_map).as_bytes())?;
    out.write_all(&(target_points.len() as u64).to_le_bytes())?;
    out.write_all(&(prefix as u64).to_le_bytes())?;
    out.write_all(&target_map[..prefix])?;
    timing.lap("points.validate_hash");
    {
        let start = std::time::Instant::now();
        let tree = Tree::new(base_points, base_bounds);
        timing.lap("points.base_index");
        tracing::debug!(seconds = start.elapsed().as_secs_f64(), "points base index");
        // Closed at the end of this scope, before the reverse search opens its own.
        let gpu = if base_points.0.is_empty() || target_points.0.is_empty() {
            None
        } else {
            Gpu::with_tree(&tree, preference)
        };
        let start = std::time::Instant::now();
        let candidates = candidates.as_deref_mut().unwrap_or_default();
        let mut target_label = 0u32;
        for group in target_points.0.chunks(batch * WIDTH) {
            let encoded: Vec<_> = group
                .par_chunks(BLOCK * WIDTH)
                .map(|points| {
                    block::encode(
                        base_points,
                        Points(points),
                        &tree,
                        gpu.as_ref(),
                        pairing.is_some(),
                    )
                })
                .collect::<io::Result<_>>()?;
            for block in encoded {
                for base_label in block.candidates {
                    if base_label != NONE {
                        let i = base_label as usize;
                        let previous = map_get(candidates, i);
                        // Only the closest provisional target per base can be reciprocal.
                        // The reverse tree still checks all other targets within this radius.
                        if previous == NONE || {
                            let p = base_points.at(base_label);
                            squared(p, target_points.at(target_label))
                                < squared(p, target_points.at(previous))
                        } {
                            map_set(candidates, i, target_label);
                        }
                    }
                    target_label += 1;
                }
                out.write_all(&[block.mode])?;
                put_frame(&mut out, &block.labels)?;
                put_frame(&mut out, &block.residual)?;
            }
        }
        tracing::debug!(
            seconds = start.elapsed().as_secs_f64(),
            "points query and residual encoding"
        );
        timing.lap("points.forward_residuals");
    }
    out.write_all(&target_map[suffix..])?;
    let digest = out.hash.finalize();
    out.inner.write_all(digest.as_bytes())?;
    out.flush()?;
    drop(out);
    timing.lap("points.finish_patch");

    if let Some(file) = &mut pairing_file {
        write_pairing(
            file.as_file_mut(),
            base_points,
            target_points,
            target_bounds,
            candidates.as_deref().unwrap_or_default(),
            preference,
        )?;
        timing.lap("points.pairing");
    }
    patch_file.as_file().sync_all()?;
    if let Some((file, path)) = pairing_file.zip(pairing.as_ref()) {
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|err| err.error)?;
    }
    if let Err(err) = patch_file.persist_noclobber(&patch) {
        // The patch is published last. Roll back only the pairing created above.
        if let Some(pairing) = &pairing {
            fs::remove_file(pairing)?;
        }
        return Err(err.error);
    }
    timing.lap("points.sync_publish");
    Ok(())
}

/// Keep the candidate pairs that are also uniquely nearest in reverse.
fn write_pairing(
    file: &mut File,
    base_points: Points<'_>,
    target_points: Points<'_>,
    target_bounds: Bounds,
    candidates: &[u8],
    preference: Option<bool>,
) -> io::Result<()> {
    let batch = BLOCK * batch_blocks();
    let mut labels = empty_label_map(file, target_points.len())?;
    if !base_points.0.is_empty() && !target_points.0.is_empty() {
        let mut timing = super::profile::Timer::start();
        let start = std::time::Instant::now();
        let tree = Tree::new(target_points, target_bounds);
        timing.lap("pairing.target_index");
        tracing::debug!(
            seconds = start.elapsed().as_secs_f64(),
            "points target index"
        );
        let gpu = Gpu::with_tree(&tree, preference);
        let start = std::time::Instant::now();
        let paired = labels.as_deref_mut().unwrap_or_default();
        for (group_index, group) in candidates.chunks(batch * 4).enumerate() {
            let start_label = group_index * batch;
            let pairs: Vec<Vec<_>> = group
                .par_chunks(BLOCK * 4)
                .enumerate()
                .map(|(block, labels)| {
                    let first = start_label + block * BLOCK;
                    let pending = labels.chunks_exact(4).enumerate().filter_map(|(i, raw)| {
                        let target = u32::from_le_bytes(raw.try_into().unwrap());
                        (target != NONE).then_some((target, (first + i) as u32))
                    });
                    match &gpu {
                        Some(gpu) => reverse_on_gpu(
                            gpu,
                            base_points,
                            target_points,
                            &tree,
                            pending.collect(),
                        ),
                        None => pending
                            .filter(|&(target, base)| {
                                is_reciprocal(base_points, target_points, &tree, target, base)
                            })
                            .collect(),
                    }
                })
                .collect();
            for (target, base) in pairs.into_iter().flatten() {
                map_set(paired, target as usize, base);
            }
        }
        tracing::debug!(
            seconds = start.elapsed().as_secs_f64(),
            "points reciprocal verification"
        );
        timing.lap("pairing.reverse");
    }
    if let Some(labels) = labels {
        labels.flush()?;
    }
    Ok(())
}

/// Whether `target` is the unique nearest target of the base point `base`.
fn is_reciprocal(
    base_points: Points<'_>,
    target_points: Points<'_>,
    tree: &Tree<'_>,
    target: u32,
    base: u32,
) -> bool {
    let query = base_points.at(base);
    tree.is_unique(query, target, squared(query, target_points.at(target)))
}

/// The `(target, base)` candidates that are reciprocal, as [`is_reciprocal`] decides,
/// with the reverse nearest searches of one block on the GPU.
fn reverse_on_gpu(
    gpu: &Gpu,
    base_points: Points<'_>,
    target_points: Points<'_>,
    tree: &Tree<'_>,
    candidates: Vec<(u32, u32)>,
) -> Vec<(u32, u32)> {
    if candidates.is_empty() {
        return candidates;
    }
    // The base points of one block's candidates, staged contiguously.
    let mut queries = Vec::with_capacity(candidates.len() * WIDTH);
    for &(_, base) in &candidates {
        queries.extend_from_slice(&base_points.0[base as usize * WIDTH..][..WIDTH]);
    }
    let paired = gpu.reverse(Points(&queries), |found| {
        device_pairs(base_points, target_points, tree, &candidates, found)
    });
    paired.unwrap_or_else(|| {
        candidates
            .into_iter()
            .filter(|&(target, base)| is_reciprocal(base_points, target_points, tree, target, base))
            .collect()
    })
}

/// The reciprocal candidates, given the plugin's reverse nearest target and tie flag
/// for each candidate's base point, or `None` if any label is out of range.
///
/// An untied nearest target that is the candidate itself is unique, by the plugin's
/// contract to search exactly as `Tree::nearest`. Any other answer is decided on the
/// CPU: a different target no farther away than the candidate disproves it, and
/// everything else, ties included, is checked with `Tree::is_unique`. So the result is
/// exactly what [`is_reciprocal`] gives.
fn device_pairs(
    base_points: Points<'_>,
    target_points: Points<'_>,
    tree: &Tree<'_>,
    candidates: &[(u32, u32)],
    found: Found,
) -> Option<Vec<(u32, u32)>> {
    if found.ids.len() != candidates.len() || !found.in_range(target_points.len()) {
        return None;
    }
    let mut pairs = Vec::with_capacity(candidates.len());
    for (&(target, base), (&nearest, &tied)) in
        candidates.iter().zip(found.ids.iter().zip(&found.ties))
    {
        let unique = if nearest == target && tied == 0 {
            true
        } else {
            let query = base_points.at(base);
            let distance = squared(query, target_points.at(target));
            let disproved = nearest != target
                && nearest != NONE
                && squared(query, target_points.at(nearest)) <= distance;
            !disproved && tree.is_unique(query, target, distance)
        };
        if unique {
            pairs.push((target, base));
        }
    }
    Some(pairs)
}

/// Decode and verify a points file using only its exact base and the patch.
/// A failed verification leaves the destination absent.
pub fn decode(base: &Path, patch: &Path, output: &Path) -> io::Result<()> {
    decode_with_gpu(base, patch, output, None)
}

pub(crate) fn decode_with_gpu(
    base: &Path,
    patch: &Path,
    output: &Path,
    preference: Option<bool>,
) -> io::Result<()> {
    let output = output_path(output)?;
    let mut file = NamedTempFile::new_in(output.parent().unwrap())?;
    decode_to(
        base,
        patch,
        BufWriter::with_capacity(BUFFER, file.as_file_mut()),
        preference,
    )?;
    file.as_file().sync_all()?;
    file.persist_noclobber(output).map_err(|err| err.error)?;
    Ok(())
}

/// Run the complete decoder without storing its output, which must have exactly
/// the given size and BLAKE3 hash.
pub(crate) fn verify(
    base: &Path,
    patch: &Path,
    (size, hash): (u64, blake3::Hash),
) -> io::Result<()> {
    // A newly encoded patch must restore on a CPU-only machine.
    if decode_to(base, patch, io::sink(), Some(false))? != (size, hash) {
        return Err(invalid("points patch does not restore the expected target"));
    }
    Ok(())
}

/// Stream the decoded file to `out` and return its verified size and hash.
/// `out` may already have received bytes when an error is returned.
fn decode_to(
    base: &Path,
    patch: &Path,
    out: impl Write,
    preference: Option<bool>,
) -> io::Result<(u64, blake3::Hash)> {
    if !patch.metadata()?.is_file() {
        return Err(invalid("points patch is not a regular file"));
    }
    let mut patch = HashIo::new(BufReader::with_capacity(BUFFER, File::open(patch)?));
    if &read::<8>(&mut patch)? != MAGIC {
        return Err(invalid("unsupported points patch version"));
    }
    let base_size = u64::from_le_bytes(read(&mut patch)?);
    let base_hash = read::<32>(&mut patch)?;
    let base_map = map_points(base)?;
    if base_size != base_map.len() as u64 || base_hash != *blake3::hash(&base_map).as_bytes() {
        return Err(invalid("points base identity mismatch"));
    }
    let base_points = open_payload(&base_map, base)?;
    let target_size = u64::from_le_bytes(read(&mut patch)?);
    let target_hash = read::<32>(&mut patch)?;
    let count = u64::from_le_bytes(read(&mut patch)?);
    let prefix = u64::from_le_bytes(read(&mut patch)?);
    let suffix = count
        .checked_mul(WIDTH as u64)
        .and_then(|bytes| prefix.checked_add(bytes))
        .and_then(|end| target_size.checked_sub(end))
        .filter(|_| count <= u64::from(NONE))
        .ok_or_else(|| invalid("invalid points target dimensions"))?;
    // With no points there is nothing for the plugin to predict from or to decode.
    let gpu = if count == 0 || base_points.0.is_empty() {
        None
    } else {
        Gpu::decoder(base_points, preference)
    };
    let mut out = HashIo::new(out);
    copy_exact(&mut patch, &mut out, prefix)?;
    let group_len = batch_blocks() * BLOCK;
    for start in (0..count).step_by(group_len) {
        let end = count.min(start + group_len as u64);
        let mut blocks = Vec::new();
        for start in (start..end).step_by(BLOCK) {
            let len = (end - start).min(BLOCK as u64) as usize;
            let [mode] = read(&mut patch)?;
            let labels = frame(&mut patch, len * 4)?;
            let residual = frame(&mut patch, len * WIDTH)?;
            blocks.push((len, mode, labels, residual));
        }
        let decoded: Vec<_> = blocks
            .into_par_iter()
            .map(|(len, mode, labels, residual)| {
                let mut decompressor = zstd::bulk::Decompressor::new()?;
                let labels = decompress(&mut decompressor, &labels, len * 4)?;
                let residual = decompress(&mut decompressor, &residual, len * WIDTH)?;
                block::decode(base_points, gpu.as_ref(), &labels, mode, &residual)
            })
            .collect::<io::Result<_>>()?;
        for block in decoded {
            out.write_all(&block)?;
        }
    }
    copy_exact(&mut patch, &mut out, suffix)?;
    if read::<32>(&mut patch.inner)? != *patch.hash.finalize().as_bytes()
        || patch.inner.read(&mut [0u8])? != 0
    {
        return Err(invalid("points patch checksum mismatch or trailing bytes"));
    }
    let hash = out.hash.finalize();
    if target_size != out.hash.count() || target_hash != *hash.as_bytes() {
        return Err(invalid("decoded points target identity mismatch"));
    }
    out.flush()?;
    Ok((target_size, hash))
}

#[cfg(test)]
mod tests;
