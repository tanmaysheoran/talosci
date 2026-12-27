//! Content-addressed chunk storage (`ChunkSink` / `ChunkSource`, `InMemoryChunkStore`, `FsChunkStore`).
//!
//! Chunk identity is ALWAYS `BLAKE3(uncompressed_bytes)` so compression level or Zstd version
//! never affects chunk hashes. On disk, each `.chk` file starts with a 1-byte framing tag:
//! - `0x00` = raw uncompressed bytes follow
//! - `0x01` = Zstd-compressed bytes follow

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::cas::chunker::{chunk_ranges, ChunkSlice, CDC_AVG_SIZE};
use crate::cas::durability::{self, checkpoint, Event};
use crate::cas::hash::Hash;
use crate::cas::immutable::ImmutableRoot;
use crate::error::{Result, TalosError};
use crate::repo::config::GpuBackend;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

mod group;
pub(crate) use group::Payload;

const FLAG_RAW: u8 = 0x00;
const FLAG_ZSTD: u8 = 0x01;
const ZSTD_LEVEL: i32 = 3;
/// Minimum byte length before attempting Zstd compression.
const MIN_COMPRESS_LEN: usize = 128;

fn batch_len(count: usize) -> usize {
    if count < 2 {
        return 1;
    }
    rayon::current_num_threads().min(4)
}

/// Reference to a single chunk within a stream or blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkRef {
    pub hash: Hash,
    pub offset: u64,
    pub size: u64,
}

/// Sink interface for writing chunks (isolated trait so mesh codec can run against memory or disk).
pub trait ChunkSink: Send + Sync {
    /// Store `bytes` as a single chunk (never passed through FastCDC).
    fn put(&self, bytes: &[u8]) -> Result<ChunkRef>;

    /// Split `bytes` with FastCDC and store each chunk, returning offset-ordered `ChunkRef`s.
    fn put_stream(&self, bytes: &[u8]) -> Result<Vec<ChunkRef>> {
        let ranges = chunk_ranges(bytes);
        let mut refs = Vec::with_capacity(ranges.len());
        let put = |slice: &ChunkSlice| -> Result<ChunkRef> {
            let mut r = self.put(&bytes[slice.offset..slice.offset + slice.length])?;
            r.offset = slice.offset as u64;
            Ok(r)
        };
        for batch in ranges.chunks(batch_len(ranges.len())) {
            if let [single] = batch {
                refs.push(put(single)?);
            } else {
                refs.extend(batch.par_iter().map(put).collect::<Result<Vec<_>>>()?);
            }
        }
        Ok(refs)
    }
}

/// Source interface for reading verified uncompressed chunk bytes by hash.
pub trait ChunkSource: Send + Sync {
    fn get(&self, hash: &Hash) -> Result<Vec<u8>>;
    fn exists(&self, hash: &Hash) -> bool;

    /// Per-repository compute preference. None leaves explicit plugin overrides in effect.
    fn gpu_preference(&self) -> Option<bool> {
        None
    }

    /// Backend selected independently of whether GPU acceleration is enabled.
    fn gpu_backend(&self) -> GpuBackend {
        GpuBackend::Cuda
    }

    /// Preference for CUDA-only paths, including when the selected backend is unavailable.
    fn cuda_preference(&self) -> Option<bool> {
        match self.gpu_backend() {
            GpuBackend::Cuda => self.gpu_preference(),
            GpuBackend::Vulkan => Some(false),
        }
    }

    /// Directory for disk-backed scratch files used by file-oriented codecs.
    fn scratch_directory(&self) -> Option<&Path> {
        None
    }

    /// Read and concatenate a list of `ChunkRef`s into one contiguous buffer.
    fn get_stream(&self, chunks: &[ChunkRef]) -> Result<Vec<u8>> {
        let total: usize = chunks.iter().map(|c| c.size as usize).sum();
        let mut out = Vec::with_capacity(total);
        read_chunks(self, chunks, |bytes| {
            out.extend_from_slice(bytes);
            Ok(())
        })?;
        Ok(out)
    }
}

/// Decompress and verify a bounded batch in parallel. File writes and the
/// incremental content hash always see the original byte order.
pub(crate) fn read_chunks<S: ChunkSource + ?Sized>(
    source: &S,
    chunks: &[ChunkRef],
    mut consume: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let read = |chunk: &ChunkRef| -> Result<Vec<u8>> {
        let bytes = source.get(&chunk.hash)?;
        if bytes.len() as u64 != chunk.size {
            return Err(TalosError::ChunkCorrupted {
                expected: format!("{} bytes ({})", chunk.size, chunk.hash),
                actual: format!("{} bytes", bytes.len()),
            });
        }
        Ok(bytes)
    };
    for batch in chunks.chunks(batch_len(chunks.len())) {
        if let [single] = batch {
            consume(&read(single)?)?;
        } else {
            for bytes in batch.par_iter().map(read).collect::<Result<Vec<_>>>()? {
                consume(&bytes)?;
            }
        }
    }
    Ok(())
}

/// Thread-safe in-memory chunk store for fast unit/property tests and in-memory benchmarks.
#[derive(Debug, Default, Clone)]
pub struct InMemoryChunkStore {
    inner: Arc<RwLock<HashMap<Hash, Vec<u8>>>>,
}

impl InMemoryChunkStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.inner.read().expect("lock poisoned").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn stored_raw_bytes(&self) -> usize {
        self.inner
            .read()
            .expect("lock poisoned")
            .values()
            .map(Vec::len)
            .sum()
    }

    pub fn all_hashes(&self) -> Vec<Hash> {
        self.inner
            .read()
            .expect("lock poisoned")
            .keys()
            .copied()
            .collect()
    }
}

impl ChunkSink for InMemoryChunkStore {
    fn put(&self, bytes: &[u8]) -> Result<ChunkRef> {
        let hash = Hash::of_bytes(bytes);
        let mut map = self.inner.write().expect("lock poisoned");
        map.entry(hash).or_insert_with(|| bytes.to_vec());
        Ok(ChunkRef {
            hash,
            offset: 0,
            size: bytes.len() as u64,
        })
    }
}

impl ChunkSource for InMemoryChunkStore {
    fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
        self.inner
            .read()
            .expect("lock poisoned")
            .get(hash)
            .cloned()
            .ok_or_else(|| TalosError::ChunkNotFound(hash.to_hex()))
    }

    fn exists(&self, hash: &Hash) -> bool {
        self.inner.read().expect("lock poisoned").contains_key(hash)
    }
}

/// On-disk sharded atomic chunk store (`.talos/store/chunks/<ab>/<cd>/<hash>.chk`).
#[derive(Debug, Clone)]
pub struct FsChunkStore {
    root: ImmutableRoot,
    pub(crate) gpu: Option<bool>,
    pub(crate) backend: GpuBackend,
    pub(crate) gpu_override: Option<bool>,
}

impl FsChunkStore {
    pub(crate) fn at(root: PathBuf) -> Self {
        Self {
            root: ImmutableRoot::new(root),
            gpu: Some(false),
            backend: GpuBackend::Cuda,
            gpu_override: None,
        }
    }

    pub fn new(chunks_root: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self {
            root: ImmutableRoot::create(chunks_root.into())?,
            gpu: None,
            backend: GpuBackend::Cuda,
            gpu_override: None,
        })
    }

    pub(crate) fn owned_by(root: PathBuf, owner: PathBuf) -> Result<Self> {
        Ok(Self {
            root: ImmutableRoot::owned_by(root, owner)?,
            gpu: None,
            backend: GpuBackend::Cuda,
            gpu_override: None,
        })
    }

    pub(crate) fn cuda_preference(&self) -> Option<bool> {
        ChunkSource::cuda_preference(self)
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub(crate) fn immutable_root(&self) -> &ImmutableRoot {
        &self.root
    }

    pub fn chunk_path(&self, hash: &Hash) -> PathBuf {
        let (p1, p2) = hash.shard_prefix();
        self.root()
            .join(p1)
            .join(p2)
            .join(format!("{}.chk", hash.to_hex()))
    }

    fn store(&self, hash: &Hash, encode: impl FnOnce() -> Vec<u8>) -> Result<()> {
        let path = self.chunk_path(hash);
        self.root
            .put(&path, encode, |framed| verify_frame(framed, hash))?;
        checkpoint(Event::ChunkStored, &path)
    }

    pub(crate) fn confirm(&self, hashes: &[Hash]) -> Result<()> {
        let mut paths = Vec::with_capacity(hashes.len());
        for hash in hashes {
            let path = self.chunk_path(hash);
            if !durability::entry_present(&path)? {
                return Err(TalosError::ChunkNotFound(hash.to_hex()));
            }
            paths.push(path);
        }
        self.root.confirm(&paths, |position, framed| {
            verify_frame(framed, &hashes[position])
        })
    }

    /// Return the raw on-disk framed bytes of a stored chunk (for zero-recompression remote sync).
    pub fn get_framed(&self, hash: &Hash) -> Result<Vec<u8>> {
        let path = self.chunk_path(hash);
        if !durability::entry_present(&path)? {
            return Err(TalosError::ChunkNotFound(hash.to_hex()));
        }
        read_file_bytes(&path)
    }

    /// Verify and store raw framed chunk bytes pulled from a remote.
    pub fn put_framed_verified(&self, expected: &Hash, framed: &[u8]) -> Result<()> {
        verify_frame(framed, expected)?;
        self.store(expected, || framed.to_vec())
    }

    /// Store a chunk for which [`compressed_frame_len`] already returned `None`,
    /// skipping the repeated compression attempt. The hash is still verified.
    pub(crate) fn put_incompressible(&self, expected: &Hash, bytes: &[u8]) -> Result<()> {
        let actual = Hash::of_bytes(bytes);
        if actual != *expected {
            return Err(TalosError::ChunkCorrupted {
                expected: expected.to_hex(),
                actual: actual.to_hex(),
            });
        }
        self.store(expected, || frame(FLAG_RAW, bytes))
    }

    /// Return the on-disk compressed byte size of a chunk, if present.
    pub fn disk_size(&self, hash: &Hash) -> Result<u64> {
        let meta = fs::metadata(self.chunk_path(hash))?;
        Ok(meta.len())
    }

    /// Delete a chunk from disk (used by `talos gc`). Returns reclaimed disk bytes.
    pub fn delete(&self, hash: &Hash) -> Result<u64> {
        let path = self.chunk_path(hash);
        if !path.exists() {
            return Ok(0);
        }
        let size = fs::metadata(&path)?.len();
        fs::remove_file(&path)?;
        Ok(size)
    }

    /// List every chunk hash currently present on disk.
    pub fn list_all(&self) -> Result<Vec<Hash>> {
        let mut hashes = Vec::new();
        if !self.root().exists() {
            return Ok(hashes);
        }
        for entry in walkdir::WalkDir::new(self.root()).min_depth(3).max_depth(3) {
            let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
            if entry.file_type().is_file() {
                if let Some(stem) = entry.path().file_stem().and_then(|s| s.to_str()) {
                    if entry.path().extension().and_then(|e| e.to_str()) == Some("chk") {
                        if let Ok(h) = Hash::from_hex(stem) {
                            hashes.push(h);
                        }
                    }
                }
            }
        }
        Ok(hashes)
    }
}

/// Zstd payload for `raw`, or `None` when the chunk is stored uncompressed.
fn compress_chunk(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() < MIN_COMPRESS_LEN {
        return None;
    }
    zstd::bulk::compress(raw, ZSTD_LEVEL)
        .ok()
        .filter(|compressed| compressed.len() < (raw.len() * 95) / 100)
}

/// Framed size of `raw` if it would be stored compressed; `None` means a raw
/// frame of [`raw_frame_len`] bytes.
pub(crate) fn compressed_frame_len(raw: &[u8]) -> Option<u64> {
    compress_chunk(raw).map(|compressed| 1 + compressed.len() as u64)
}

pub(crate) fn raw_frame_len(raw: &[u8]) -> u64 {
    1 + raw.len() as u64
}

fn frame(flag: u8, payload: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(1 + payload.len());
    framed.push(flag);
    framed.extend_from_slice(payload);
    framed
}

/// Encode raw bytes into our self-describing framed chunk payload.
pub(crate) fn encode_chunk_frame(raw: &[u8]) -> Vec<u8> {
    match compress_chunk(raw) {
        Some(compressed) => frame(FLAG_ZSTD, &compressed),
        None => frame(FLAG_RAW, raw),
    }
}

/// Decode a framed chunk payload back to raw bytes.
pub(crate) fn decode_chunk_frame(framed: &[u8], expected_hash: &Hash) -> Result<Vec<u8>> {
    if framed.is_empty() {
        return Err(TalosError::ChunkCorrupted {
            expected: expected_hash.to_hex(),
            actual: "empty chunk file".to_string(),
        });
    }
    match framed[0] {
        FLAG_RAW => Ok(framed[1..].to_vec()),
        FLAG_ZSTD => {
            zstd::stream::decode_all(&framed[1..]).map_err(|e| TalosError::ChunkCorrupted {
                expected: expected_hash.to_hex(),
                actual: format!("zstd decode failure: {e}"),
            })
        }
        other => Err(TalosError::ChunkCorrupted {
            expected: expected_hash.to_hex(),
            actual: format!("unknown chunk frame tag 0x{other:02x}"),
        }),
    }
}

pub(crate) fn verify_frame(framed: &[u8], expected: &Hash) -> Result<()> {
    let actual = match framed.split_first() {
        Some((&FLAG_RAW, raw)) => Hash::of_bytes(raw),
        Some((&FLAG_ZSTD, encoded)) => {
            let mut digest = blake3::Hasher::new();
            zstd::stream::copy_decode(encoded, &mut digest).map_err(|e| {
                TalosError::ChunkCorrupted {
                    expected: expected.to_hex(),
                    actual: format!("zstd decode failure: {e}"),
                }
            })?;
            Hash(*digest.finalize().as_bytes())
        }
        _ => return decode_chunk_frame(framed, expected).map(drop),
    };
    check_digest(expected, actual)
}

pub(crate) fn verified_chunk(framed: &[u8], expected: &Hash) -> Result<Vec<u8>> {
    let raw = decode_chunk_frame(framed, expected)?;
    check_digest(expected, Hash::of_bytes(&raw))?;
    Ok(raw)
}

fn check_digest(expected: &Hash, actual: Hash) -> Result<()> {
    if actual != *expected {
        return Err(TalosError::ChunkCorrupted {
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(())
}

/// Replace `path` atomically and sync its containing directory before returning.
///
/// An error can be reported after the new contents became visible. Inspect the file before retrying.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    durability::replace_file(path, bytes)
}

/// Helper to read a complete file into memory cleanly.
pub fn read_file_bytes(path: &Path) -> Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let len = f.metadata().map(|m| m.len() as usize).unwrap_or(0);
    let mut buf = Vec::with_capacity(len);
    std::io::Read::read_to_end(&mut f, &mut buf)?;
    Ok(buf)
}

impl ChunkSink for FsChunkStore {
    fn put_stream(&self, bytes: &[u8]) -> Result<Vec<ChunkRef>> {
        let ranges = chunk_ranges(bytes);
        let hashes = self.put_all(&ranges, CDC_AVG_SIZE as usize, |slice| {
            let raw = bytes[slice.offset..][..slice.length].to_vec();
            Ok((Hash::of_bytes(&raw), Payload::Raw(raw)))
        })?;
        let refs = ranges.iter().zip(hashes).map(|(slice, hash)| ChunkRef {
            hash,
            offset: slice.offset as u64,
            size: slice.length as u64,
        });
        Ok(refs.collect())
    }

    fn put(&self, bytes: &[u8]) -> Result<ChunkRef> {
        let hash = Hash::of_bytes(bytes);
        self.store(&hash, || encode_chunk_frame(bytes))?;
        Ok(ChunkRef {
            hash,
            offset: 0,
            size: bytes.len() as u64,
        })
    }
}

impl ChunkSource for FsChunkStore {
    fn gpu_preference(&self) -> Option<bool> {
        self.gpu_override.or(self.gpu)
    }

    fn gpu_backend(&self) -> GpuBackend {
        self.backend
    }

    fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
        let path = self.chunk_path(hash);
        if !path.exists() {
            return Err(TalosError::ChunkNotFound(hash.to_hex()));
        }
        verified_chunk(&read_file_bytes(&path)?, hash)
    }

    fn exists(&self, hash: &Hash) -> bool {
        self.chunk_path(hash).exists()
    }

    fn scratch_directory(&self) -> Option<&Path> {
        Some(
            self.root()
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(self.root()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fs_chunk_store_compresses_compressible_and_skips_incompressible() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();

        let zeros = vec![0u8; 64 * 1024];
        let r1 = store.put(&zeros).unwrap();
        let on_disk_1 = store.disk_size(&r1.hash).unwrap();
        assert!(
            on_disk_1 < 512,
            "expected strong zstd compression, got {on_disk_1}"
        );
        assert_eq!(store.get(&r1.hash).unwrap(), zeros);

        let mut rand_buf = vec![0u8; 4096];
        let mut s: u64 = 0xdead_beef_cafe_babe;
        for b in &mut rand_buf {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (s >> 56) as u8;
        }
        let r2 = store.put(&rand_buf).unwrap();
        let raw_file = fs::read(store.chunk_path(&r2.hash)).unwrap();
        assert_eq!(raw_file[0], FLAG_RAW);
        assert_eq!(store.get(&r2.hash).unwrap(), rand_buf);

        assert_eq!(compressed_frame_len(&zeros), Some(on_disk_1));
        assert_eq!(compressed_frame_len(&rand_buf), None);
        assert_eq!(raw_frame_len(&rand_buf), raw_file.len() as u64);
        store.delete(&r2.hash).unwrap();
        assert!(store.put_incompressible(&r2.hash, &zeros).is_err());
        assert!(!store.exists(&r2.hash));
        store.put_incompressible(&r2.hash, &rand_buf).unwrap();
        assert_eq!(fs::read(store.chunk_path(&r2.hash)).unwrap(), raw_file);
    }

    #[test]
    fn fs_chunk_store_detects_bitflip_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();
        let data = b"front_wing_endplate_v1".repeat(20);
        let r = store.put(&data).unwrap();
        let p = store.chunk_path(&r.hash);
        let mut raw = fs::read(&p).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xFF;
        fs::write(&p, raw).unwrap();

        let err = store.get(&r.hash).unwrap_err();
        assert!(matches!(err, TalosError::ChunkCorrupted { .. }));
    }
}
