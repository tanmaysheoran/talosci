//! Materialize a flat polyMesh delta, or a raw chunk stream, into a file. Raw bases
//! are rebuilt directly from CAS; no lookup by base content hash and no recursive
//! layout decoding.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use tempfile::{NamedTempFile, TempDir};

use super::{ChunkRef, ChunkSource, Hash, Layout, LayoutBody, PolyMeshRole, PolyMeshStream};
use crate::error::{Result, TalosError};
use crate::polymesh::profile::Timer;
use crate::polymesh::{decode_with_gpu, points};

pub(crate) fn write_stream<S: ChunkSource + ?Sized>(
    source: &S,
    chunks: &[ChunkRef],
    expected_hash: Hash,
    path: &Path,
) -> Result<()> {
    stream_chunks(source, chunks, expected_hash, &mut File::create_new(path)?)
}

/// Atomically write a raw layout with bounded parallel read-ahead.
pub(crate) fn decode_raw_file<S: ChunkSource + ?Sized>(
    layout: &Layout,
    chunks: &[ChunkRef],
    source: &S,
    dest: &Path,
) -> Result<()> {
    write_atomic(dest, |tmp| decode_raw_to(layout, chunks, source, tmp))
}

pub(crate) fn decode_raw_to<S: ChunkSource + ?Sized>(
    layout: &Layout,
    chunks: &[ChunkRef],
    source: &S,
    out: &mut impl Write,
) -> Result<()> {
    let total = chunks
        .iter()
        .try_fold(0u64, |total, chunk| total.checked_add(chunk.size))
        .ok_or_else(|| TalosError::MeshCodec("raw chunk sizes overflow".into()))?;
    check_size(layout, total)?;
    stream_chunks(source, chunks, layout.content_hash, out)
}

fn stream_chunks<S: ChunkSource + ?Sized>(
    source: &S,
    chunks: &[ChunkRef],
    expected_hash: Hash,
    out: &mut impl Write,
) -> Result<()> {
    let mut hasher = blake3::Hasher::new();
    super::store::read_chunks(source, chunks, |bytes| {
        hasher.update(bytes);
        out.write_all(bytes)?;
        Ok(())
    })?;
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

fn check_size(layout: &Layout, size: u64) -> Result<()> {
    if size != layout.size_bytes {
        return Err(TalosError::MeshCodec(format!(
            "decoded size mismatch: expected {}, got {size}",
            layout.size_bytes
        )));
    }
    Ok(())
}

fn create_parent(dest: &Path) -> Result<&Path> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    Ok(parent)
}

/// Publish through a synced temporary sibling; an error leaves `dest` untouched.
pub(crate) fn write_atomic(
    dest: &Path,
    write: impl FnOnce(&mut NamedTempFile) -> Result<()>,
) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(create_parent(dest)?)?;
    write(&mut tmp)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dest).map_err(|err| err.error)?;
    Ok(())
}

fn publish_copy(layout: &Layout, path: &Path, dest: &Path) -> Result<()> {
    write_atomic(dest, |tmp| copy_verified(layout, path, tmp))
}

/// Verify a private scratch file, then rename it over `dest` without copying it.
fn publish_move(layout: &Layout, path: &Path, dest: &Path) -> Result<()> {
    let mut timing = Timer::start();
    copy_verified(layout, path, &mut io::sink())?;
    timing.lap("publish.rehash");
    let file = OpenOptions::new().write(true).open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.sync_all()?;
    drop(file);
    create_parent(dest)?;
    if fs::rename(path, dest).is_ok() {
        timing.lap("publish.sync_rename");
        return Ok(());
    }
    publish_copy(layout, path, dest)
}

fn copy_verified(layout: &Layout, path: &Path, out: &mut impl Write) -> Result<()> {
    let mut input = File::open(path)?;
    check_size(layout, input.metadata()?.len())?;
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
            return check_size(layout, size);
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])?;
    }
    check_size(layout, size)?;
    check_hash(layout.content_hash, hasher)
}

struct CachedTopology {
    scratch: TempDir,
    base: Vec<PolyMeshStream>,
    patch: PolyMeshStream,
    chunks: Vec<ChunkRef>,
    /// Copy outputs instead of moving them, because this mesh is wanted repeatedly.
    retain: bool,
}

impl CachedTopology {
    fn output(&self, role: PolyMeshRole) -> PathBuf {
        self.scratch.path().join("decoded").join(role.file_name())
    }

    /// The verified raw base points, if they are exactly the requested stream.
    fn base_points(&self, stream: &PolyMeshStream, refs: &[ChunkRef]) -> Option<PathBuf> {
        (self.base[0] == *stream && self.chunks.starts_with(refs))
            .then(|| self.scratch.path().join(BASE_POINTS))
    }
}

const BASE_POINTS: &str = "base-points";

/// A short-lived cache of the most recently decoded topology and its base points.
/// Each output is independently verified against its own layout before publication.
///
/// Publishing a file moves it out of the cache, so identical meshes at several
/// paths need a second decode. That one is retained and copied from: published
/// files are mutable and are never read back.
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
        self.with_decoded(layout, source, false, |path, _| {
            copy_verified(layout, path, &mut bytes)
        })?;
        Ok(bytes)
    }

    pub(crate) fn decode_file<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
        dest: &Path,
    ) -> Result<()> {
        self.with_decoded(layout, source, false, |path, movable| {
            if movable {
                publish_move(layout, path, dest)
            } else {
                publish_copy(layout, path, dest)
            }
        })
    }

    /// `use_output` receives the scratch file and whether it may move that file away.
    fn with_decoded<S: ChunkSource + ?Sized, T>(
        &mut self,
        layout: &Layout,
        source: &S,
        check_space: bool,
        use_output: impl FnOnce(&Path, bool) -> Result<T>,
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
        let mut retain = false;
        let mut cached_points = None;
        if topology {
            if let Some(cached) = &self.topology {
                if cached.base == *base && cached.patch == *patch && cached.chunks == *chunks {
                    let path = cached.output(*role);
                    if path.try_exists()? {
                        let mut timing = Timer::start();
                        let result = use_output(&path, !cached.retain);
                        timing.lap("restore.publish_sibling");
                        return result;
                    }
                    retain = true;
                }
            }
            self.topology = None;
        } else if let Some(cached) = &self.topology {
            cached_points = cached.base_points(&base[0], &chunks[..base[0].chunk_count as usize]);
        }

        let mut timing = Timer::start();
        let scratch = scratch::create(source)?;
        if check_space {
            let mut sizes: Vec<_> = base.iter().map(|stream| stream.size).collect();
            sizes.extend([patch.size, layout.size_bytes]);
            scratch::require(scratch.path(), "polyMesh inputs and output", &sizes)?;
        }
        let inputs = tempfile::tempdir_in(scratch.path())?;
        let base_dir = inputs.path().join("base");
        fs::create_dir(&base_dir)?;
        let mut remaining = chunks.as_slice();
        for (name, stream) in PolyMeshRole::BASE_NAMES.into_iter().zip(base) {
            let (refs, tail) = remaining.split_at(stream.chunk_count as usize);
            if cached_points.is_none() {
                write_stream(source, refs, stream.hash, &base_dir.join(name))?;
            }
            remaining = tail;
        }
        let patch_path = inputs.path().join("patch");
        timing.lap("restore.base_streams");
        write_stream(source, remaining, patch.hash, &patch_path)?;
        timing.lap("restore.patch_streams");
        let decoded = scratch.path().join("decoded");

        if topology {
            if check_space {
                scratch::require_outputs(layout, *role, &patch_path)?;
            }
            decode_with_gpu(
                &base_dir,
                &patch_path,
                &decoded,
                None,
                source.cuda_preference(),
            )?;
            timing.lap("restore.topology");
            fs::rename(base_dir.join("points"), scratch.path().join(BASE_POINTS))?;
            inputs.close()?;
            timing.lap("restore.clean_inputs");
            let result = use_output(&decoded.join(role.file_name()), !retain)?;
            timing.lap("restore.publish_topology");
            self.topology = Some(CachedTopology {
                scratch,
                base: base.clone(),
                patch: patch.clone(),
                chunks: chunks.clone(),
                retain,
            });
            Ok(result)
        } else {
            let base_points = cached_points.unwrap_or_else(|| base_dir.join("points"));
            points::decode_with_gpu(
                &base_points,
                &patch_path,
                &decoded,
                source.cuda_preference(),
            )?;
            timing.lap("restore.points");
            inputs.close()?;
            timing.lap("restore.clean_inputs");
            let result = use_output(&decoded, true);
            timing.lap("restore.publish_points");
            result
        }
    }
}

pub(crate) mod scratch;
#[cfg(test)]
mod tests;
