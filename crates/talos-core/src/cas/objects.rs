//! Content-addressed canonical JSON object store (`.talos/store/objects/<ab>/<cd>/<hash>.json`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::cas::durability::{self, checkpoint, Event};
use crate::cas::hash::Hash;
use crate::cas::immutable::ImmutableRoot;
use crate::cas::store::read_file_bytes;
use crate::error::{Result, TalosError};

/// Serialize an object into deterministic canonical JSON bytes and return `(Hash, Vec<u8>)`.
pub fn serialize_canonical<T: Serialize>(obj: &T) -> Result<(Hash, Vec<u8>)> {
    let bytes = serde_json::to_vec(obj)?;
    let hash = Hash::of_bytes(&bytes);
    Ok((hash, bytes))
}

fn verify_object(bytes: &[u8], expected: &Hash) -> Result<()> {
    let actual = Hash::of_bytes(bytes);
    if actual != *expected {
        return Err(TalosError::ChunkCorrupted {
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct FsObjectStore {
    root: ImmutableRoot,
}

impl FsObjectStore {
    pub(crate) fn at(root: PathBuf) -> Self {
        Self {
            root: ImmutableRoot::new(root),
        }
    }

    pub fn new(objects_root: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self {
            root: ImmutableRoot::create(objects_root.into())?,
        })
    }

    pub(crate) fn owned_by(root: PathBuf, owner: PathBuf) -> Result<Self> {
        Ok(Self {
            root: ImmutableRoot::owned_by(root, owner)?,
        })
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub fn object_path(&self, hash: &Hash) -> PathBuf {
        let (p1, p2) = hash.shard_prefix();
        self.root()
            .join(p1)
            .join(p2)
            .join(format!("{}.json", hash.to_hex()))
    }

    /// Store a serializable metadata object idempotently, returning its content-addressed `Hash`.
    pub fn put<T: Serialize>(&self, obj: &T) -> Result<Hash> {
        let (hash, bytes) = serialize_canonical(obj)?;
        self.store(&hash, bytes)?;
        Ok(hash)
    }

    pub(crate) fn put_verified(&self, expected: &Hash, bytes: &[u8]) -> Result<()> {
        verify_object(bytes, expected)?;
        self.store(expected, bytes.to_vec())
    }

    fn store(&self, expected: &Hash, bytes: Vec<u8>) -> Result<()> {
        let path = self.object_path(expected);
        self.root
            .put(&path, || bytes, |stored| verify_object(stored, expected))?;
        checkpoint(Event::ObjectStored, &path)
    }

    pub(crate) fn confirm(&self, hashes: &[Hash]) -> Result<()> {
        let mut paths = Vec::with_capacity(hashes.len());
        for hash in hashes {
            let path = self.object_path(hash);
            if !durability::entry_present(&path)? {
                return Err(TalosError::ObjectNotFound(hash.to_hex()));
            }
            paths.push(path);
        }
        self.root.confirm(&paths, |position, stored| {
            verify_object(stored, &hashes[position])
        })
    }

    /// Read and deserialize a stored metadata object, verifying its BLAKE3 hash.
    pub fn get<T: DeserializeOwned>(&self, hash: &Hash) -> Result<T> {
        let path = self.object_path(hash);
        if !path.exists() {
            return Err(TalosError::ObjectNotFound(hash.to_hex()));
        }
        let bytes = read_file_bytes(&path)?;
        verify_object(&bytes, hash)?;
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
        if !self.root().exists() {
            return Ok(hashes);
        }
        for entry in walkdir::WalkDir::new(self.root()).min_depth(3).max_depth(3) {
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
