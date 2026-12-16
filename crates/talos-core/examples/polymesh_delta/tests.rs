use std::fs;

use super::*;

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

    // A well-framed patch with a forged target digest must fail after staging, before publish.
    let mut wrong_digest = good_patch;
    wrong_digest[MAGIC.len() + BASE_FILES.len() * 40 + 8] ^= 1;
    let end = wrong_digest.len() - 32;
    let hash = blake3::hash(&wrong_digest[..end]);
    wrong_digest[end..].copy_from_slice(hash.as_bytes());
    fs::write(&fixture.patch, wrong_digest).unwrap();
    assert!(fixture
        .decode()
        .unwrap_err()
        .to_string()
        .contains("identity"));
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
    assert_eq!(
        publish_dir(&stage, &fixture.output).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(stage.is_dir());
    assert!(fixture.output.is_dir());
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
