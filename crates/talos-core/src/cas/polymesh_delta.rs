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
    // Every chunk must match its declared length, so checking the declared total
    // up front also fixes the final size before anything is written.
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
    // Topology outputs follow the umask; match what a NamedTempFile would publish.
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
    // Usually a different filesystem. A failed rename changes neither path, and a
    // destination that cannot be replaced at all also fails in the copy.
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
        self.with_decoded(layout, source, |path, _| {
            copy_verified(layout, path, &mut bytes)
        })?;
        Ok(bytes)
    }

    pub(crate) fn verify<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
    ) -> Result<()> {
        self.with_decoded(layout, source, |path, _| {
            copy_verified(layout, path, &mut io::sink())
        })
    }

    pub(crate) fn decode_file<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
        dest: &Path,
    ) -> Result<()> {
        self.with_decoded(layout, source, |path, movable| {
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
            // Drop the previous on-disk mesh before building another.
            self.topology = None;
        } else if let Some(cached) = &self.topology {
            cached_points = cached.base_points(&base[0], &chunks[..base[0].chunk_count as usize]);
        }

        let mut timing = Timer::start();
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
            // Only a points layout can reuse its base, and that is its only base.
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
            decode_with_gpu(
                &base_dir,
                &patch_path,
                &decoded,
                None,
                source.gpu_preference(),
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
            points::decode_with_gpu(&base_points, &patch_path, &decoded, source.gpu_preference())?;
            timing.lap("restore.points");
            inputs.close()?;
            timing.lap("restore.clean_inputs");
            let result = use_output(&decoded, true);
            timing.lap("restore.publish_points");
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::cas::{ChunkSink, InMemoryChunkStore};
    use crate::mesh::decode_layout_to_file;
    use crate::polymesh::encode_topology;

    // Indices into `Fixture::layouts` and `Fixture::target`.
    const POINTS: usize = 0;
    const FACES: usize = 1;
    const OWNER: usize = 2;
    const NEIGHBOUR: usize = 3;
    /// Five base files and one patch, each a single chunk in this tiny fixture.
    const TOPOLOGY_READS: usize = 6;

    struct Source {
        store: InMemoryChunkStore,
        scratch: PathBuf,
        reads: AtomicUsize,
    }

    impl Source {
        fn new(scratch: &Path) -> Self {
            Self {
                store: InMemoryChunkStore::new(),
                scratch: scratch.into(),
                reads: AtomicUsize::new(0),
            }
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::Relaxed)
        }
    }

    impl ChunkSource for Source {
        fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            self.store.get(hash)
        }

        fn exists(&self, hash: &Hash) -> bool {
            self.store.exists(hash)
        }

        fn scratch_directory(&self) -> Option<&Path> {
            Some(&self.scratch)
        }

        fn get_stream(&self, _: &[ChunkRef]) -> Result<Vec<u8>> {
            panic!("file outputs must not be assembled in memory")
        }
    }

    fn labels(values: &[u32]) -> Vec<u8> {
        let mut bytes = format!("{}\n(", values.len()).into_bytes();
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
        bytes.push(b')');
        bytes
    }

    /// Files in `BASE_NAMES` order.
    fn mesh(note: &str, shift: f64) -> [Vec<u8>; 5] {
        let foam = |object: &str, class: &str, contents: &[u8]| {
            let mut file = format!(
                "/* {note} */\nFoamFile {{ format binary; class {class}; \
                 arch \"LSB;label=32;scalar=64\"; object {object}; }}\n"
            )
            .into_bytes();
            file.extend_from_slice(contents);
            file.push(b'\n');
            file
        };
        let mut points = b"8\n(".to_vec();
        points.extend((0..24).flat_map(|i| (f64::from(i) + shift).to_le_bytes()));
        points.push(b')');
        let mut faces = labels(&[0, 4, 7, 10, 13]);
        faces.push(b'\n');
        faces.extend(labels(&[0, 1, 2, 3, 1, 2, 4, 0, 1, 6, 0, 2, 5]));
        [
            foam("points", "vectorField", &points),
            foam("faces", "faceCompactList", &faces),
            foam("owner", "labelList", &labels(&[0, 0, 0, 1])),
            foam(
                "neighbour",
                "labelList",
                &labels(&[1, u32::MAX, u32::MAX, u32::MAX]),
            ),
            foam(
                "boundary",
                "polyBoundaryMesh",
                b"1\n(wall { type wall; startFace 1; nFaces 3; })",
            ),
        ]
    }

    struct Fixture {
        root: TempDir,
        source: Source,
        target: [Vec<u8>; 5],
        layouts: Vec<Layout>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let path = |name: &str| root.path().join(name);
            let base = mesh("base", 0.0);
            let target = mesh("target", 0.01);
            for (dir, files) in [("base", &base), ("target", &target)] {
                fs::create_dir(path(dir)).unwrap();
                for (name, bytes) in PolyMeshRole::BASE_NAMES.into_iter().zip(files) {
                    fs::write(path(dir).join(name), bytes).unwrap();
                }
            }
            points::encode(
                &path("base/points"),
                &path("target/points"),
                &path("points.patch"),
                &path("pairing"),
                root.path(),
            )
            .unwrap();
            encode_topology(
                &path("base"),
                &path("target"),
                &path("pairing"),
                &path("topology.patch"),
                root.path(),
            )
            .unwrap();

            let scratch = path("scratch");
            fs::create_dir(&scratch).unwrap();
            let source = Source::new(&scratch);
            let store = |bytes: &[u8]| {
                let refs = source.store.put_stream(bytes).unwrap();
                let stream = PolyMeshStream {
                    chunk_count: refs.len() as u32,
                    size: bytes.len() as u64,
                    hash: Hash::of_bytes(bytes),
                };
                (stream, refs)
            };
            let layouts = PolyMeshRole::OUTPUTS
                .into_iter()
                .zip(&target)
                .map(|(role, output)| {
                    let (inputs, patch) = if role == PolyMeshRole::Points {
                        (&base[..1], "points.patch")
                    } else {
                        (&base[..], "topology.patch")
                    };
                    let (streams, mut chunks): (Vec<_>, Vec<_>) =
                        inputs.iter().map(|bytes| store(bytes)).unzip();
                    let (patch, patch_refs) = store(&fs::read(path(patch)).unwrap());
                    chunks.push(patch_refs);
                    Layout::polymesh_delta_v1(
                        Hash::of_bytes(output),
                        output.len() as u64,
                        role,
                        streams,
                        patch,
                        chunks.concat(),
                    )
                })
                .collect();
            Self {
                root,
                source,
                target,
                layouts,
            }
        }

        fn dest(&self, name: &str) -> PathBuf {
            self.root.path().join("out").join(name)
        }

        fn publish(&self, decoder: &mut PolyMeshDecoder, index: usize, name: &str) {
            let dest = self.dest(name);
            decoder
                .decode_file(&self.layouts[index], &self.source, &dest)
                .unwrap();
            assert_eq!(fs::read(&dest).unwrap(), self.target[index], "{name}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&dest).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600, "{name}");
            }
        }
    }

    #[test]
    fn siblings_are_moved_from_one_decode_and_points_reuse_the_verified_base() {
        let fixture = Fixture::new();
        let mut decoder = PolyMeshDecoder::default();
        for index in [FACES, NEIGHBOUR, OWNER] {
            fixture.publish(&mut decoder, index, PolyMeshRole::BASE_NAMES[index]);
            let cached = decoder.topology.as_ref().unwrap();
            assert!(!cached.output(PolyMeshRole::OUTPUTS[index]).exists());
            assert_eq!(fixture.source.reads(), TOPOLOGY_READS);
        }
        // Only the points patch is read; its base came from the topology decode.
        fixture.publish(&mut decoder, POINTS, "points");
        assert_eq!(fixture.source.reads(), TOPOLOGY_READS + 1);

        // Different base metadata must not match the cached points.
        let cached = decoder.topology.as_ref().unwrap();
        let mut stream = cached.base[0].clone();
        assert!(cached.base_points(&stream, &cached.chunks[..1]).is_some());
        assert!(cached.base_points(&stream, &cached.chunks[1..2]).is_none());
        stream.hash = Hash::ZERO;
        assert!(cached.base_points(&stream, &cached.chunks[..1]).is_none());
    }

    #[test]
    fn repeated_roles_decode_once_more_and_never_read_published_files() {
        let fixture = Fixture::new();
        let mut decoder = PolyMeshDecoder::default();
        fixture.publish(&mut decoder, FACES, "a");
        fs::write(fixture.dest("a"), b"edited in place").unwrap();
        for name in ["b", "c", "d"] {
            fixture.publish(&mut decoder, FACES, name);
            fs::write(fixture.dest(name), b"edited in place").unwrap();
        }
        fixture.publish(&mut decoder, OWNER, "owner");
        decoder
            .verify(&fixture.layouts[FACES], &fixture.source)
            .unwrap();
        assert_eq!(fixture.source.reads(), 2 * TOPOLOGY_READS);
    }

    #[test]
    fn failed_publication_keeps_the_destination_and_the_cached_output() {
        let fixture = Fixture::new();
        let mut decoder = PolyMeshDecoder::default();
        fixture.publish(&mut decoder, OWNER, "owner");
        let dest = fixture.dest("faces");
        fs::write(&dest, b"keep me").unwrap();

        let mut wrong_size = fixture.layouts[FACES].clone();
        wrong_size.size_bytes += 1;
        let mut wrong_hash = fixture.layouts[FACES].clone();
        wrong_hash.content_hash = Hash::ZERO;
        for wrong in [wrong_size, wrong_hash] {
            assert!(decoder.decode_file(&wrong, &fixture.source, &dest).is_err());
            assert_eq!(fs::read(&dest).unwrap(), b"keep me");
        }

        // Neither the rename nor the copy can replace a non-empty directory.
        let blocked = fixture.dest("blocked");
        fs::create_dir(&blocked).unwrap();
        fs::write(blocked.join("child"), b"keep me").unwrap();
        assert!(decoder
            .decode_file(&fixture.layouts[FACES], &fixture.source, &blocked)
            .is_err());
        assert_eq!(fs::read(blocked.join("child")).unwrap(), b"keep me");
        // No temporary siblings: only owner, faces and the blocked directory.
        assert_eq!(fs::read_dir(dest.parent().unwrap()).unwrap().count(), 3);

        fixture.publish(&mut decoder, FACES, "faces");
        assert_eq!(fixture.source.reads(), TOPOLOGY_READS);
    }

    #[test]
    fn raw_files_stream_by_chunk_and_fail_without_replacing_the_destination() {
        let root = tempfile::tempdir().unwrap();
        let source = Source::new(root.path());
        let mut chunks = vec![
            source.store.put(b"first chunk, ").unwrap(),
            source.store.put(b"second chunk").unwrap(),
        ];
        chunks[1].offset = chunks[0].size;
        let bytes = b"first chunk, second chunk";
        let good = Layout::raw_cdc(Hash::of_bytes(bytes), bytes.len() as u64, chunks.clone());

        let dest = root.path().join("out/raw");
        fs::create_dir(dest.parent().unwrap()).unwrap();
        fs::write(&dest, b"keep me").unwrap();
        let mut wrong_size = good.clone();
        wrong_size.size_bytes += 1;
        let mut wrong_hash = good.clone();
        wrong_hash.content_hash = Hash::ZERO;
        // The total still matches, but neither chunk has its declared length.
        let mut shifted = chunks.clone();
        shifted[0].size -= 1;
        shifted[1].size += 1;
        let wrong_chunk = Layout::raw_cdc(good.content_hash, good.size_bytes, shifted);
        // A missing second chunk must also leave the destination untouched.
        let mut missing = chunks;
        missing[1].hash = Hash::ZERO;
        let missing = Layout::raw_cdc(good.content_hash, good.size_bytes, missing);
        for wrong in [wrong_size, wrong_hash, wrong_chunk, missing] {
            assert!(decode_layout_to_file(&wrong, &source, &dest).is_err());
            assert_eq!(fs::read(&dest).unwrap(), b"keep me");
            assert_eq!(fs::read_dir(dest.parent().unwrap()).unwrap().count(), 1);
        }

        decode_layout_to_file(&good, &source, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        let empty = Layout::raw_cdc(Hash::of_bytes(b""), 0, Vec::new());
        decode_layout_to_file(&empty, &source, &dest).unwrap();
        assert!(fs::read(&dest).unwrap().is_empty());
    }
}
