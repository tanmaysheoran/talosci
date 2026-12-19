use std::fs;
use std::path::PathBuf;

use super::{decode_topology as decode, encode_topology as encode, *};
use crate::polymesh::container;

const BASE: &[&[u32]] = &[&[0, 1, 2, 3], &[1, 2, 4], &[0, 1, 6], &[0, 2, 5]];
const TARGET: &[&[u32]] = &[&[0, 2, 4, 5], &[0, 1, 4], &[3, 2, 0], &[2, 6, 4]];
const VERTEX_MAP: &[u32] = &[2, 5, 1, 4, 0, 3, 6, NONE];

fn raw_words(labels: &[u32]) -> Vec<u8> {
    labels
        .iter()
        .flat_map(|label| label.to_le_bytes())
        .collect()
}

fn list(labels: &[u32], separator: &str) -> Vec<u8> {
    let mut bytes = format!("{} {separator}\n(", labels.len()).into_bytes();
    bytes.extend(raw_words(labels));
    bytes.push(b')');
    bytes
}

fn write_foam(dir: &Path, object: &str, class: &str, contents: &[u8], style: &str) {
    let mut file = format!(
        "/* header: {style} */\r\nFoamFile {{ format binary; class {class}; \
        arch \"LSB;label=32;scalar=64\"; object {object}; }}\n// before list\n"
    )
    .into_bytes();
    file.extend_from_slice(contents);
    file.extend_from_slice(format!("\r\n/* trailer {style} */\n\t").as_bytes());
    fs::write(dir.join(object), file).unwrap();
}

fn write_mesh(
    dir: &Path,
    polygons: &[&[u32]],
    owners: &[u32],
    neighbours: &[u32],
    internal: usize,
    style: &str,
) {
    fs::create_dir(dir).unwrap();
    let mut points = b"8\n(".to_vec();
    for i in 0..24 {
        points.extend_from_slice(&(i as f64).to_le_bytes());
    }
    points.push(b')');
    write_foam(dir, "points", "vectorField", &points, style);
    let mut offsets = vec![0];
    let mut labels = Vec::new();
    for polygon in polygons {
        labels.extend_from_slice(polygon);
        offsets.push(labels.len() as u32);
    }
    let mut faces = list(&offsets, "");
    faces.extend_from_slice(b"\r\n/* after raw offsets, before the label count */\n");
    faces.extend(list(&labels, "/* raw labels follow */"));
    write_foam(dir, "faces", "faceCompactList", &faces, style);
    let boundary = format!(
        "1\n(wall {{type wall; startFace {internal}; nFaces {};}})\n",
        polygons.len() - internal
    );
    write_foam(
        dir,
        "boundary",
        "polyBoundaryMesh",
        boundary.as_bytes(),
        style,
    );
    write_foam(
        dir,
        "owner",
        "labelList",
        &list(owners, "/* owners */"),
        style,
    );
    write_foam(dir, "neighbour", "labelList", &list(neighbours, ""), style);
}

struct Fixture {
    temp: tempfile::TempDir,
    base: PathBuf,
    target: PathBuf,
    map: PathBuf,
    patch: PathBuf,
    output: PathBuf,
}

impl Fixture {
    fn new(polygons: &[&[u32]], owners: &[u32], neighbours: &[u32], internal: usize) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("base");
        let target = temp.path().join("target");
        let map = temp.path().join("vertices.u32");
        let patch = temp.path().join("topology.delta");
        let output = temp.path().join("output");
        write_mesh(
            &base,
            BASE,
            &[0, 0, 0, 1],
            &[1, NONE, NONE, NONE],
            1,
            "base",
        );
        write_mesh(&target, polygons, owners, neighbours, internal, "target");
        fs::write(&map, raw_words(VERTEX_MAP)).unwrap();
        Self {
            temp,
            base,
            target,
            map,
            patch,
            output,
        }
    }

    fn encode(&self) -> Result<()> {
        encode(
            &self.base,
            &self.target,
            &self.map,
            &self.patch,
            self.temp.path(),
        )
    }

    fn decode(&self) -> Result<()> {
        decode(&self.base, &self.patch, &self.output)
    }

    fn remove_target_and_verify_decode(&self) {
        let expected = OUTPUT_FILES.map(|name| fs::read(self.target.join(name)).unwrap());
        fs::remove_dir_all(&self.target).unwrap();
        fs::remove_file(&self.map).unwrap();
        self.decode().unwrap();
        assert_eq!(fs::read_dir(&self.output).unwrap().count(), 3);
        for (name, bytes) in OUTPUT_FILES.into_iter().zip(expected) {
            assert_eq!(fs::read(self.output.join(name)).unwrap(), bytes, "{name}");
        }
    }

    fn assert_not_published(&self) {
        assert!(!self.output.exists());
        for entry in fs::read_dir(self.temp.path()).unwrap() {
            let name = entry.unwrap().file_name();
            assert!(!name.to_string_lossy().starts_with("polymesh-delta-"));
        }
    }
}

#[test]
fn mixed_quad_matching_and_replay_match_the_cpu_format() {
    // Repeated keys on either side must stay literal, even when their
    // rotations are far apart. Include triangles and one unpaired vertex.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let n = 4099;
    let points = n + 4;
    let mut base: Vec<Vec<u32>> = (0..n as u32)
        .map(|i| (i..i + if i % 13 == 0 { 3 } else { 4 }).collect())
        .collect();
    let flip = |id: u32| points as u32 - 1 - id;
    let mut target: Vec<Vec<u32>> = base
        .iter()
        .enumerate()
        .map(|(i, ring)| {
            let mut mapped: Vec<_> = ring.iter().copied().map(flip).collect();
            mapped.rotate_left((i / 2) % ring.len());
            if i % 2 == 0 {
                mapped.reverse();
            }
            mapped
        })
        .collect();
    base[n - 2] = base[1].clone();
    target[n - 3] = target[3].clone();
    target[4].swap(1, 2);
    let owners: Vec<_> = (0..n as u32).collect();
    let neighbours: Vec<_> = (1..3001).collect();
    let a = root.join("base");
    let b = root.join("target");
    let vertex_map = root.join("pairing");
    let mut pairs: Vec<_> = (0..points as u32).map(flip).collect();
    pairs[500] = NONE;
    fs::write(&vertex_map, raw_words(&pairs)).unwrap();
    for (path, polygons) in [(&a, base), (&b, target)] {
        face_match::tests::mesh(path, &polygons, points, &owners, &neighbours);
    }

    let cpu = root.join("cpu.patch");
    let selected = root.join("selected.patch");
    super::encode(&a, &b, &vertex_map, &cpu, root, None, Some(false)).unwrap();
    encode(&a, &b, &vertex_map, &selected, root).unwrap();
    assert_eq!(fs::read(&cpu).unwrap(), fs::read(&selected).unwrap());
    let out = root.join("decoded");
    decode(&a, &cpu, &out).unwrap();
    for name in OUTPUT_FILES {
        assert_eq!(
            fs::read(b.join(name)).unwrap(),
            fs::read(out.join(name)).unwrap()
        );
    }
}

#[test]
fn replay_offsets_cross_batches_and_the_internal_boundary() {
    let n = 4 * container::FACE_BLOCK + 3;
    let internal = container::FACE_BLOCK + 7;
    let mut polygons = vec![TARGET[3]; n];
    // Mix literals of different arities with a matched face in the final short batch.
    for face in polygons.iter_mut().step_by(5) {
        *face = TARGET[0];
    }
    polygons[n - 1] = TARGET[1];
    let owners: Vec<_> = (0..n).map(|i| (i % 2) as u32).collect();
    let neighbours: Vec<_> = owners[..internal].iter().map(|owner| 1 - owner).collect();
    let fixture = Fixture::new(&polygons, &owners, &neighbours, internal);
    let run = |n| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
    };
    run(1).install(|| fixture.encode()).unwrap();
    let serial = fs::read(&fixture.patch).unwrap();
    fs::remove_file(&fixture.patch).unwrap();
    run(4).install(|| {
        fixture.encode().unwrap();
        assert_eq!(fs::read(&fixture.patch).unwrap(), serial);
        fixture.remove_target_and_verify_decode();
    });
}

#[test]
fn fresh_decode_restores_renumbered_rotated_reversed_faces_and_swapped_incidence() {
    // Internal owner/neighbour order is descending, so a sorted endpoint prediction needs
    // residuals. The base neighbour list is padded, but the target list is not.
    let fixture = Fixture::new(TARGET, &[1, 0, 1, 1], &[0], 1);
    fixture.encode().unwrap();
    fixture.remove_target_and_verify_decode();
}

#[test]
fn fresh_decode_restores_literals_duplicates_changed_incidence_and_padding() {
    let polygons: &[&[u32]] = &[
        TARGET[0],
        TARGET[1],
        &[1, 0, 4],    // A duplicate canonical cycle must remain literal.
        &[2, 6, 7],    // Vertex 7 has no baseline pair.
        &[4, 0, 5, 2], // Same vertex set as the internal face, a different cycle.
    ];
    let fixture = Fixture::new(polygons, &[2, 1, 0, 2, 1], &[0, 2, NONE, NONE, NONE], 2);
    fixture.encode().unwrap();
    fixture.remove_target_and_verify_decode();
}

#[test]
fn wrong_base_and_bad_patches_do_not_publish_or_leave_staging() {
    let fixture = Fixture::new(TARGET, &[1, 0, 1, 1], &[0], 1);
    fixture.encode().unwrap();
    let base_file = fixture.base.join("faces");
    let good_base = fs::read(&base_file).unwrap();
    let mut wrong_base = good_base.clone();
    wrong_base[3] ^= 1;
    fs::write(&base_file, wrong_base).unwrap();
    assert!(fixture
        .decode()
        .unwrap_err()
        .to_string()
        .contains("identity"));
    fixture.assert_not_published();
    fs::write(&base_file, good_base).unwrap();

    let good_patch = fs::read(&fixture.patch).unwrap();
    fs::write(&fixture.patch, &good_patch[..good_patch.len() - 1]).unwrap();
    assert!(fixture.decode().is_err());
    fixture.assert_not_published();
    let mut wrong_patch = good_patch.clone();
    wrong_patch[8] ^= 1;
    fs::write(&fixture.patch, wrong_patch).unwrap();
    assert!(fixture.decode().unwrap_err().to_string().contains("BLAKE3"));
    fixture.assert_not_published();

    // Forging any output identity must fail before publication, including the two
    // identities checked from hashes calculated during buffered writes.
    for (index, file) in OUTPUT_FILES.iter().enumerate() {
        let mut wrong_digest = good_patch.clone();
        wrong_digest[MAGIC.len() + (BASE_FILES.len() + index) * 40 + 8] ^= 1;
        let end = wrong_digest.len() - 32;
        let hash = blake3::hash(&wrong_digest[..end]);
        wrong_digest[end..].copy_from_slice(hash.as_bytes());
        fs::write(&fixture.patch, wrong_digest).unwrap();
        let error = fixture.decode().unwrap_err().to_string();
        assert!(
            error.contains(file) && error.contains("identity"),
            "{error}"
        );
        fixture.assert_not_published();
    }
}

#[test]
fn trial_decode_matches_every_original_byte_and_identity() {
    // Padding in the neighbour target exercises the final stream writes.
    let fixture = Fixture::new(TARGET, &[1, 0, 1, 1], &[0, NONE, NONE, NONE], 1);
    fixture.encode().unwrap();
    let originals = OUTPUT_FILES.map(|name| fs::read(fixture.target.join(name)).unwrap());
    let expected = originals
        .each_ref()
        .map(|bytes| (bytes.len() as u64, blake3::hash(bytes)));
    let verify =
        |expected| verify_topology(&fixture.base, &fixture.target, &fixture.patch, expected);
    verify(expected).unwrap();

    for (index, name) in OUTPUT_FILES.into_iter().enumerate() {
        let mut wrong = expected;
        wrong[index].1 = blake3::hash(b"other");
        let error = verify(wrong).unwrap_err().to_string();
        assert!(
            error.contains(name) && error.contains("identity"),
            "{error}"
        );

        // Changes at either end, a missing byte and an extra byte must all be noticed.
        let path = fixture.target.join(name);
        let good = &originals[index];
        let mut first = good.clone();
        first[0] ^= 1;
        let mut last = good.clone();
        *last.last_mut().unwrap() ^= 1;
        let short = good[..good.len() - 1].to_vec();
        let long = [good.as_slice(), b"\n"].concat();
        for bytes in [first, last, short, long] {
            fs::write(&path, bytes).unwrap();
            assert!(verify(expected).is_err(), "{name}");
        }
        fs::write(&path, good).unwrap();
    }

    let good_patch = fs::read(&fixture.patch).unwrap();
    let mut damaged_trailer = good_patch.clone();
    *damaged_trailer.last_mut().unwrap() ^= 1;
    fs::write(&fixture.patch, damaged_trailer).unwrap();
    assert!(verify(expected).unwrap_err().to_string().contains("BLAKE3"));
    for (index, name) in OUTPUT_FILES.into_iter().enumerate() {
        let mut forged = good_patch.clone();
        forged[MAGIC.len() + (BASE_FILES.len() + index) * 40 + 8] ^= 1;
        let end = forged.len() - 32;
        let hash = blake3::hash(&forged[..end]);
        forged[end..].copy_from_slice(hash.as_bytes());
        fs::write(&fixture.patch, forged).unwrap();
        let error = verify(expected).unwrap_err().to_string();
        assert!(
            error.contains(name) && error.contains("identity"),
            "{error}"
        );
    }
    fs::write(&fixture.patch, good_patch).unwrap();
    verify(expected).unwrap();
    fixture.assert_not_published();
}

#[test]
fn never_overwrites_existing_patch_or_output_directory() {
    let fixture = Fixture::new(TARGET, &[1, 0, 1, 1], &[0], 1);
    fs::write(&fixture.patch, b"existing patch").unwrap();
    assert_eq!(
        fixture.encode().unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&fixture.patch).unwrap(), b"existing patch");
    fs::create_dir(&fixture.output).unwrap();
    assert_eq!(
        fixture.decode().unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    let stage = fixture.temp.path().join("staging");
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("faces"), b"verified staging contents").unwrap();
    let error = publish_dir(&stage, &fixture.output).unwrap_err();
    if cfg!(unix) {
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }
    assert_eq!(
        fs::read(stage.join("faces")).unwrap(),
        b"verified staging contents"
    );
    assert!(fixture.output.is_dir());
    assert_eq!(fs::read_dir(&fixture.output).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn atomic_publication_does_not_replace_a_dangling_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("staging");
    let output = tmp.path().join("output");
    let missing = tmp.path().join("missing");
    fs::create_dir(&stage).unwrap();
    std::os::unix::fs::symlink(&missing, &output).unwrap();

    assert_eq!(
        publish_dir(&stage, &output).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(stage.is_dir());
    assert_eq!(fs::read_link(&output).unwrap(), missing);
}

#[test]
fn declared_cell_counts_are_checked_with_and_without_degree_storage() {
    let fixture = Fixture::new(TARGET, &[1, 0, 1, 1], &[0], 1);
    let file = fixture.base.join("owner");
    let original = fs::read(&file).unwrap();
    let marker = b"object owner;";
    let start = original
        .windows(marker.len())
        .position(|part| part == marker)
        .unwrap();
    for count in [2, 3] {
        let note = format!("note \"nCells:{count}\"; ");
        let mut result = original[..start].to_vec();
        result.extend_from_slice(note.as_bytes());
        result.extend_from_slice(&original[start..]);
        fs::write(&file, result).unwrap();
        if count == 2 {
            assert_eq!(Mesh::open(&fixture.base).unwrap().incidence.degree, [3, 2]);
            let decoded = Mesh::open_for_decode(&fixture.base).unwrap();
            assert_eq!(decoded.incidence.cell_count(), 2);
            assert!(decoded.incidence.degree.is_empty());
        } else {
            assert!(Mesh::open(&fixture.base).is_err());
            assert!(Mesh::open_for_decode(&fixture.base).is_err());
        }
    }
}

#[test]
fn map_frames_round_trip_modular_wrapping_across_a_block_boundary() {
    let n = container::MAP_BLOCK + 5;
    let source = (0..n).map(|i| if i % 7 == 0 { NONE } else { (3 * i) as u32 });
    let mut bytes = Vec::new();
    let mut writer = Writer::new(&mut bytes);
    writer.raw(MAGIC).unwrap();
    Pack::new()
        .unwrap()
        .map(&mut writer, source.clone())
        .unwrap();
    writer.finish().unwrap();
    let mut reader = Reader::verified(&bytes).unwrap();
    let map = Unpack::new().unwrap().map(&mut reader, n).unwrap();
    assert!(map.into_iter().eq(source));
    reader.finish().unwrap();
}
