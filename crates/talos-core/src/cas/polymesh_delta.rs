//! Materialize a flat polyMesh delta. Raw bases are rebuilt directly from CAS;
//! no lookup by base content hash and no recursive layout decoding.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use tempfile::{NamedTempFile, TempDir};

use super::{ChunkRef, ChunkSource, Hash, Layout, LayoutBody, PolyMeshRole, PolyMeshStream};
use crate::error::{Result, TalosError};
use crate::polymesh::{decode_topology, points};

pub(crate) fn write_stream<S: ChunkSource + ?Sized>(
    source: &S,
    chunks: &[ChunkRef],
    expected_hash: Hash,
    path: &Path,
) -> Result<()> {
    let mut out = File::create_new(path)?;
    let mut hasher = blake3::Hasher::new();
    for chunk in chunks {
        let bytes = source.get(&chunk.hash)?;
        if bytes.len() as u64 != chunk.size {
            return Err(TalosError::ChunkCorrupted {
                expected: format!("{} bytes ({})", chunk.size, chunk.hash),
                actual: format!("{} bytes", bytes.len()),
            });
        }
        hasher.update(&bytes);
        out.write_all(&bytes)?;
    }
    check_hash(expected_hash, hasher)
}

fn check_hash(expected: Hash, hasher: blake3::Hasher) -> Result<()> {
    let actual = Hash(*hasher.finalize().as_bytes());
    if expected != actual {
        return Err(TalosError::ContentHashMismatch {
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(())
}

fn copy_verified(layout: &Layout, path: &Path, out: &mut impl Write) -> Result<()> {
    let mut input = File::open(path)?;
    let check_size = |size: u64| {
        if size == layout.size_bytes {
            Ok(())
        } else {
            Err(TalosError::MeshCodec(format!(
                "polyMesh delta decoded size mismatch: expected {}, got {size}",
                layout.size_bytes
            )))
        }
    };
    check_size(input.metadata()?.len())?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0; 64 * 1024];
    let mut size = 0u64;
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > layout.size_bytes {
            return check_size(size);
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])?;
    }
    check_size(size)?;
    check_hash(layout.content_hash, hasher)
}

struct CachedTopology {
    scratch: TempDir,
    base: Vec<PolyMeshStream>,
    patch: PolyMeshStream,
    chunks: Vec<ChunkRef>,
}

/// A short-lived cache of the most recently decoded topology. Each output is
/// independently verified against its own layout before publication.
#[derive(Default)]
pub(crate) struct PolyMeshDecoder {
    topology: Option<CachedTopology>,
}

impl PolyMeshDecoder {
    pub(crate) fn decode_bytes<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
    ) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.with_decoded(layout, source, |path| {
            copy_verified(layout, path, &mut bytes)
        })?;
        Ok(bytes)
    }

    pub(crate) fn verify<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
    ) -> Result<()> {
        self.with_decoded(layout, source, |path| {
            copy_verified(layout, path, &mut std::io::sink())
        })
    }

    pub(crate) fn decode_file<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
        dest: &Path,
    ) -> Result<()> {
        self.with_decoded(layout, source, |path| {
            let parent = dest
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            fs::create_dir_all(parent)?;
            let mut tmp = NamedTempFile::new_in(parent)?;
            copy_verified(layout, path, &mut tmp)?;
            tmp.as_file().sync_all()?;
            tmp.persist(dest).map_err(|err| err.error)?;
            Ok(())
        })
    }

    fn with_decoded<S: ChunkSource + ?Sized, T>(
        &mut self,
        layout: &Layout,
        source: &S,
        use_output: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        let LayoutBody::PolyMeshDeltaV1 {
            role,
            base,
            patch,
            chunks,
        } = &layout.body
        else {
            return Err(TalosError::MeshCodec(
                "expected a polyMesh delta layout".into(),
            ));
        };
        layout.validate_polymesh_delta()?;
        let topology = *role != PolyMeshRole::Points;
        if topology {
            if let Some(cached) = &self.topology {
                if cached.base == *base && cached.patch == *patch && cached.chunks == *chunks {
                    return use_output(
                        &cached.scratch.path().join("decoded").join(role.file_name()),
                    );
                }
            }
            // Drop the previous on-disk mesh before building another.
            self.topology = None;
        }

        let scratch = match source.scratch_directory() {
            Some(directory) => tempfile::tempdir_in(directory)?,
            None => tempfile::tempdir()?,
        };
        let inputs = tempfile::tempdir_in(scratch.path())?;
        let base_dir = inputs.path().join("base");
        fs::create_dir(&base_dir)?;
        let mut remaining = chunks.as_slice();
        for (name, stream) in PolyMeshRole::BASE_NAMES.into_iter().zip(base) {
            let (refs, tail) = remaining.split_at(stream.chunk_count as usize);
            write_stream(source, refs, stream.hash, &base_dir.join(name))?;
            remaining = tail;
        }
        let patch_path = inputs.path().join("patch");
        write_stream(source, remaining, patch.hash, &patch_path)?;
        let decoded = scratch.path().join("decoded");

        if topology {
            decode_topology(&base_dir, &patch_path, &decoded)?;
            inputs.close()?;
            let result = use_output(&decoded.join(role.file_name()))?;
            self.topology = Some(CachedTopology {
                scratch,
                base: base.clone(),
                patch: patch.clone(),
                chunks: chunks.clone(),
            });
            Ok(result)
        } else {
            points::decode(&base_dir.join("points"), &patch_path, &decoded)?;
            inputs.close()?;
            use_output(&decoded)
        }
    }
}
