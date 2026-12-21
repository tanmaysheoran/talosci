use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::cas::{ChunkSink, InMemoryChunkStore};
use crate::mesh::decode_layout_to_file;
use crate::polymesh::encode_topology;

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
    fixture.publish(&mut decoder, POINTS, "points");
    assert_eq!(fixture.source.reads(), TOPOLOGY_READS + 1);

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

    let blocked = fixture.dest("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("child"), b"keep me").unwrap();
    assert!(decoder
        .decode_file(&fixture.layouts[FACES], &fixture.source, &blocked)
        .is_err());
    assert_eq!(fs::read(blocked.join("child")).unwrap(), b"keep me");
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
    let mut shifted = chunks.clone();
    shifted[0].size -= 1;
    shifted[1].size += 1;
    let wrong_chunk = Layout::raw_cdc(good.content_hash, good.size_bytes, shifted);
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
