//! Content-addressed canonical JSON object store (`.talos/store/objects/<ab>/<cd>/<hash>.json`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::cas::hash::Hash;
use crate::cas::store::{atomic_write, read_file_bytes};
use crate::error::{Result, TalosError};

/// Serialize an object into deterministic canonical JSON bytes and return `(Hash, Vec<u8>)`.
pub fn serialize_canonical<T: Serialize>(obj: &T) -> Result<(Hash, Vec<u8>)> {
    let bytes = serde_json::to_vec(obj)?;
    let hash = Hash::of_bytes(&bytes);
    Ok((hash, bytes))
}

#[derive(Debug, Clone)]
pub struct FsObjectStore {
    root: PathBuf,
}

impl FsObjectStore {
    pub(crate) fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn new(objects_root: impl Into<PathBuf>) -> Result<Self> {
        let root = objects_root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn object_path(&self, hash: &Hash) -> PathBuf {
        let (p1, p2) = hash.shard_prefix();
        self.root
            .join(p1)
            .join(p2)
            .join(format!("{}.json", hash.to_hex()))
    }

    /// Store a serializable metadata object idempotently, returning its content-addressed `Hash`.
    pub fn put<T: Serialize>(&self, obj: &T) -> Result<Hash> {
        let (hash, bytes) = serialize_canonical(obj)?;
        let path = self.object_path(&hash);
        if !path.exists() {
            atomic_write(&path, &bytes)?;
        }
        Ok(hash)
    }

    /// Read and deserialize a stored metadata object, verifying its BLAKE3 hash.
    pub fn get<T: DeserializeOwned>(&self, hash: &Hash) -> Result<T> {
        let path = self.object_path(hash);
        if !path.exists() {
            return Err(TalosError::ObjectNotFound(hash.to_hex()));
        }
        let bytes = read_file_bytes(&path)?;
        let actual = Hash::of_bytes(&bytes);
        if actual != *hash {
            return Err(TalosError::ChunkCorrupted {
                expected: hash.to_hex(),
                actual: actual.to_hex(),
            });
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn exists(&self, hash: &Hash) -> bool {
        self.object_path(hash).exists()
    }

    /// Delete an object from disk (used by `talos gc`). Returns reclaimed disk bytes.
    pub fn delete(&self, hash: &Hash) -> Result<u64> {
        let path = self.object_path(hash);
        if !path.exists() {
            return Ok(0);
        }
        let size = fs::metadata(&path)?.len();
        fs::remove_file(&path)?;
        Ok(size)
    }

    /// List every object hash stored on disk.
    pub fn list_all(&self) -> Result<Vec<Hash>> {
        let mut hashes = Vec::new();
        if !self.root.exists() {
            return Ok(hashes);
        }
        for entry in walkdir::WalkDir::new(&self.root).min_depth(3).max_depth(3) {
            let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
            if entry.file_type().is_file() {
                if let Some(stem) = entry.path().file_stem().and_then(|s| s.to_str()) {
                    if entry.path().extension().and_then(|e| e.to_str()) == Some("json") {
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
