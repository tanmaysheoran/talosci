use std::io::{ErrorKind, Read};

use super::*;

impl TalosRepo {
    /// Maximum number of unique keys in one stored-length lookup.
    pub const STORED_LENGTH_BATCH: usize = 1024;

    /// Return exported byte lengths in request order, with None for missing keys.
    ///
    /// A length is accounting metadata, not evidence of content integrity or durability.
    pub fn stored_lengths(&self, kind: &str, hashes: &[Hash]) -> Result<Vec<Option<u64>>> {
        if hashes.len() > Self::STORED_LENGTH_BATCH {
            return Err(TalosError::InvalidOperation(format!(
                "measure at most {} keys at once",
                Self::STORED_LENGTH_BATCH
            )));
        }
        if !matches!(kind, "chunk" | "object" | "layout") {
            return Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            )));
        }
        let mut seen = HashSet::with_capacity(hashes.len());
        for hash in hashes {
            if !seen.insert(hash) {
                return Err(TalosError::InvalidOperation(format!(
                    "duplicate {kind} key {hash}"
                )));
            }
        }
        hashes
            .iter()
            .map(|hash| match kind {
                "chunk" => self.stored_chunk_length(hash),
                "object" => self.stored_object_length(hash),
                _ => self.stored_layout_length(hash),
            })
            .collect()
    }

    /// Read one measured transfer member and validate the bytes being returned.
    pub fn export_verified_blob(&self, kind: &str, hash: &Hash, length: u64) -> Result<Vec<u8>> {
        if !(1..=64 * 1024 * 1024).contains(&length) {
            return Err(TalosError::InvalidOperation(
                "invalid transfer member size".into(),
            ));
        }
        let selected = || {
            self.index
                .get_layout(hash)?
                .map(|row| row.layout_id)
                .ok_or_else(|| TalosError::LayoutNotFound(hash.to_hex()))
        };
        let (root, path, expected) = match kind {
            "chunk" => (self.chunks.root(), self.chunks.chunk_path(hash), *hash),
            "object" => (self.objects.root(), self.objects.object_path(hash), *hash),
            "layout" => {
                let id = selected()?;
                (self.objects.root(), self.objects.object_path(&id), id)
            }
            _ => return Err(TalosError::InvalidOperation("unknown transfer kind".into())),
        };
        let (file, size) = open_regular(root, &path)?.ok_or_else(|| changed_file(&path))?;
        if size != length {
            return Err(changed_file(&path));
        }
        let mut data = Vec::with_capacity(length as usize);
        file.take(length + 1).read_to_end(&mut data)?;
        if data.len() as u64 != length {
            return Err(changed_file(&path));
        }
        if kind == "chunk" {
            crate::cas::store::verify_frame(&data, hash)?;
        } else {
            let actual = Hash::of_bytes(&data);
            if actual != expected {
                return Err(TalosError::ChunkCorrupted {
                    expected: expected.to_hex(),
                    actual: actual.to_hex(),
                });
            }
            if kind == "layout" {
                let layout: Layout = serde_json::from_slice(&data)?;
                if layout.content_hash != *hash || selected()? != expected {
                    return Err(changed_file(&path));
                }
                layout.validate()?;
            }
        }
        Ok(data)
    }

    pub(crate) fn stored_chunk_length(&self, hash: &Hash) -> Result<Option<u64>> {
        Ok(open_regular(self.chunks.root(), &self.chunks.chunk_path(hash))?.map(|(_, len)| len))
    }

    pub(crate) fn stored_object_length(&self, hash: &Hash) -> Result<Option<u64>> {
        Ok(open_regular(self.objects.root(), &self.objects.object_path(hash))?.map(|(_, len)| len))
    }

    fn stored_layout_length(&self, content: &Hash) -> Result<Option<u64>> {
        let Some(row) = self.index.get_layout(content)? else {
            return Ok(None);
        };
        let measured = self.stored_object_length(&row.layout_id)?;
        if self
            .index
            .get_layout(content)?
            .as_ref()
            .map(|row| row.layout_id)
            != Some(row.layout_id)
        {
            return Err(TalosError::InvalidOperation(format!(
                "layout for {content} changed while it was measured"
            )));
        }
        measured
            .map(Some)
            .ok_or_else(|| TalosError::ObjectNotFound(row.layout_id.to_hex()))
    }

    pub(crate) fn load_transfer_layout(&self, content: &Hash) -> Result<Option<(Layout, u64)>> {
        let Some(row) = self.index.get_layout(content)? else {
            return Ok(None);
        };
        let path = self.objects.object_path(&row.layout_id);
        let (mut file, length) = open_regular(self.objects.root(), &path)?
            .ok_or_else(|| TalosError::ObjectNotFound(row.layout_id.to_hex()))?;
        let mut raw = Vec::new();
        file.read_to_end(&mut raw)?;
        if raw.len() as u64 != length {
            return Err(changed_file(&path));
        }
        let actual = Hash::of_bytes(&raw);
        if actual != row.layout_id {
            return Err(TalosError::ChunkCorrupted {
                expected: row.layout_id.to_hex(),
                actual: actual.to_hex(),
            });
        }
        let layout: Layout = serde_json::from_slice(&raw)?;
        if layout.content_hash != *content {
            return Err(TalosError::ContentHashMismatch {
                expected: content.to_hex(),
                actual: layout.content_hash.to_hex(),
            });
        }
        layout.validate()?;
        Ok(Some((layout, length)))
    }
}

fn open_regular(root: &Path, path: &Path) -> Result<Option<(File, u64)>> {
    let (Some(leaf), Some(prefix)) = (path.parent(), path.ancestors().nth(2)) else {
        return Err(changed_file(path));
    };
    if prefix.parent() != Some(root) {
        return Err(changed_file(path));
    }
    for shard in [prefix, leaf] {
        match fs::symlink_metadata(shard) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(TalosError::InvalidOperation(format!(
                    "'{}' is not a regular storage directory",
                    shard.display()
                )))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
    }
    let before = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => {
            return Err(TalosError::InvalidOperation(format!(
                "'{}' is not a regular storage file",
                path.display()
            )));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let file = File::open(path)?;
    let after = file.metadata()?;
    if !after.is_file() || before.len() != after.len() {
        return Err(changed_file(path));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
            return Err(changed_file(path));
        }
    }
    Ok(Some((file, after.len())))
}

fn changed_file(path: &Path) -> TalosError {
    TalosError::InvalidOperation(format!(
        "'{}' changed while it was measured",
        path.display()
    ))
}
