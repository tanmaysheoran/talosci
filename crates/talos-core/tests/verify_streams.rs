use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rand::seq::SliceRandom;
use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde_json::{json, Value};
use talos_core::cas::{
    ChunkRef, ChunkSink, Hash, Layout, ENCODING_POLYMESH_DELTA_V1, ENCODING_UGRID_V1,
};
use talos_core::mesh::generate_parametric_wing_stl;
use talos_core::objects::ActorType;
use talos_core::repo::config::RepoConfig;
use talos_core::repo::{AddOptions, AddedFileReport, TalosRepo};

const MESH: &str = "constant/polyMesh";
const POINTS: usize = 12_000;

fn foam(name: &str, class: &str, payload: &[u8]) -> Vec<u8> {
    let format = if name == "boundary" {
        "ascii"
    } else {
        "binary"
    };
    let mut bytes = format!(
        "FoamFile {{ version 2.0; format {format}; class {class}; \
         arch \"LSB;label=32;scalar=64\"; object {name}; }}\n"
    )
    .into_bytes();
    bytes.extend_from_slice(payload);
    bytes.push(b'\n');
    bytes
}

fn labels(values: &[u32]) -> Vec<u8> {
    let mut bytes = format!("{}\n(", values.len()).into_bytes();
    bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    bytes.push(b')');
    bytes
}

fn mesh(target: bool) -> [(&'static str, Vec<u8>); 5] {
    let cells = POINTS - 3;
    let mut point_ids: Vec<_> = (0..POINTS as u32).collect();
    let mut cell_ids: Vec<_> = (0..cells as u32).collect();
    if target {
        let mut renumbering = ChaCha8Rng::seed_from_u64(901);
        point_ids.shuffle(&mut renumbering);
        cell_ids.shuffle(&mut renumbering);
    }
    let id = |point: usize| point_ids[point];
    let mut coordinates = vec![[0; 24]; POINTS];
    let mut noise = ChaCha8Rng::seed_from_u64(42);
    for point in 0..POINTS {
        let mut row = [0; 24];
        for (axis, slot) in row.chunks_exact_mut(8).enumerate() {
            let grid = [point, point % 4 % 2, point % 4 / 2][axis] as f64;
            let jitter = f64::from(noise.next_u32()) / f64::from(u32::MAX) * 0.2;
            slot.copy_from_slice(&(grid + jitter).to_le_bytes());
        }
        coordinates[id(point) as usize] = row;
    }
    let mut faces = Vec::new();
    let mut owner = Vec::new();
    let mut neighbour = Vec::new();
    for cell in 0..cells - 1 {
        let mut vertices = [cell + 1, cell + 2, cell + 3];
        let (first, second) = (cell_ids[cell], cell_ids[cell + 1]);
        if first > second {
            vertices.reverse();
        }
        faces.extend(vertices.map(id));
        owner.push(first.min(second));
        neighbour.push(first.max(second));
    }
    let mut outside = |vertices: [usize; 3], cell: usize| {
        faces.extend(vertices.map(id));
        owner.push(cell_ids[cell]);
    };
    outside([0, 2, 1], 0);
    for cell in 0..cells {
        outside([cell, cell + 1, cell + 3], cell);
        outside([cell, cell + 3, cell + 2], cell);
    }
    outside([cells, cells + 1, cells + 2], cells - 1);

    let mut points = format!("{POINTS}\n(").into_bytes();
    points.extend(coordinates.concat());
    points.push(b')');
    let offsets: Vec<_> = (0..=owner.len() as u32).map(|face| face * 3).collect();
    let faces = [labels(&offsets), b"\n".to_vec(), labels(&faces)].concat();
    let boundary = format!(
        "1\n(wall {{ type wall; startFace {}; nFaces {}; }})",
        neighbour.len(),
        owner.len() - neighbour.len()
    );
    let mut files = [
        ("points", foam("points", "vectorField", &points)),
        ("faces", foam("faces", "faceCompactList", &faces)),
        ("owner", foam("owner", "labelList", &labels(&owner))),
        (
            "neighbour",
            foam("neighbour", "labelList", &labels(&neighbour)),
        ),
        (
            "boundary",
            foam("boundary", "polyBoundaryMesh", boundary.as_bytes()),
        ),
    ];
    if target {
        for (_, bytes) in &mut files {
            bytes.extend_from_slice(b"// target\n");
        }
    }
    files
}

struct Fixture {
    root: tempfile::TempDir,
    repo: TalosRepo,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        drop(TalosRepo::init(root.path(), true).unwrap());
        let path = root.path().join(".talos/config.toml");
        let mut config = RepoConfig::load(&path).unwrap();
        config.codec.ugrid = true;
        config.codec.polymesh_delta = true;
        config.save(&path).unwrap();
        let repo = TalosRepo::open(root.path()).unwrap();
        Self { root, repo }
    }

    fn add(&self, path: &str, files: &[(&str, Vec<u8>)]) -> Vec<AddedFileReport> {
        for (name, bytes) in files {
            let file = self.root.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
        let added = self
            .repo
            .add(&[path.into()], &AddOptions::default())
            .unwrap();
        self.repo
            .commit(
                "Files",
                Some("Test"),
                ActorType::Human,
                vec![],
                None,
                vec![],
            )
            .unwrap();
        added
    }

    fn polymesh(&self) -> BTreeMap<String, AddedFileReport> {
        let revision = |target| mesh(target).map(|(name, bytes)| (format!("{MESH}/{name}"), bytes));
        let mut added = Vec::new();
        for target in [false, true] {
            let files = revision(target);
            let files: Vec<_> = files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.clone()))
                .collect();
            added = self.add(MESH, &files);
        }
        added
            .into_iter()
            .map(|report| (report.path[MESH.len() + 1..].into(), report))
            .collect()
    }

    fn layout(&self, content: &Hash) -> Value {
        serde_json::from_slice(&self.repo.export_raw_blob("layout", content).unwrap()).unwrap()
    }

    fn import(&self, layout: &Value, content: Hash) {
        let mut layout = layout.clone();
        layout["content_hash"] = json!(content);
        self.repo
            .import_raw_blob("layout", &content, &serde_json::to_vec(&layout).unwrap())
            .unwrap();
    }

    fn check(&self) -> Vec<String> {
        let control = self.root.path().join(".talos");
        let before = files(&control);
        let report = TalosRepo::fsck(self.root.path()).unwrap();
        assert!(files(&control) == before, "fsck changed the repository");
        report.errors.into_iter().collect()
    }
}

fn files(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let bytes = if path.is_dir() {
                pending.push(path.clone());
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            found.insert(path, bytes);
        }
    }
    found
}

fn chunk(repo: &TalosRepo, bytes: &[u8], offset: u64) -> ChunkRef {
    ChunkRef {
        offset,
        ..repo.chunks().put(bytes).unwrap()
    }
}

#[test]
fn every_representation_is_verified_without_repository_writes() {
    let fixture = Fixture::new();
    let mut raw = vec![0; 600_000];
    ChaCha8Rng::seed_from_u64(7).fill_bytes(&mut raw);
    fixture.add("raw.bin", &[("raw.bin", raw)]);
    fixture.add("empty.bin", &[("empty.bin", Vec::new())]);
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    let wing = fixture.add("wing.stl", &[("wing.stl", wing)]).remove(0);
    assert_eq!(wing.encoding, "mesh-cells-v1");
    let mut grid = vec![0; 28];
    grid[..4].copy_from_slice(&20_000_u32.to_be_bytes());
    for point in 0..20_000 {
        let (x, y) = ((point % 250) as f32, (point / 250) as f32);
        for value in [x, y, (point as f32).sin() * 5.0] {
            grid.extend(value.to_be_bytes());
        }
    }
    let grid = fixture
        .add("grid.b4.ugrid", &[("grid.b4.ugrid", grid)])
        .remove(0);
    assert_eq!(grid.encoding, ENCODING_UGRID_V1);
    let deltas = fixture.polymesh();
    for role in ["points", "faces", "owner", "neighbour"] {
        assert_eq!(deltas[role].encoding, ENCODING_POLYMESH_DELTA_V1, "{role}");
    }
    assert_eq!(fixture.check(), Vec::<String>::new());

    let mut expected = Vec::new();
    for (index, report) in [&wing, &grid, &deltas["points"], &deltas["owner"]]
        .into_iter()
        .enumerate()
    {
        let wrong = Hash::of_bytes(&[index as u8]);
        fixture.import(&fixture.layout(&report.content_hash), wrong);
        expected.push(wrong.to_hex());
    }
    let errors = fixture.check();
    assert_eq!(errors.len(), expected.len(), "{errors:?}");
    for wrong in expected {
        assert!(errors.iter().any(|error| error.contains(&wrong)), "{wrong}");
    }
}

#[test]
fn raw_streams_reject_wrong_order_length_and_final_hash() {
    let fixture = Fixture::new();
    let repo = &fixture.repo;
    let first = chunk(repo, b"first chunk, ", 0);
    let second = chunk(repo, b"second chunk", first.size);
    let whole = b"first chunk, second chunk";
    let size = whole.len() as u64;
    let layout = |content, size, chunks| {
        let layout = Layout::raw_cdc(content, size, chunks);
        serde_json::to_value(layout).unwrap()
    };
    let good = Hash::of_bytes(whole);
    fixture.import(
        &layout(good, size, vec![first.clone(), second.clone()]),
        good,
    );
    assert_eq!(fixture.check(), Vec::<String>::new());

    let swapped = vec![
        ChunkRef {
            offset: 0,
            ..second.clone()
        },
        ChunkRef {
            offset: second.size,
            ..first.clone()
        },
    ];
    let shifted = vec![
        ChunkRef {
            size: first.size - 1,
            ..first.clone()
        },
        ChunkRef {
            offset: first.size - 1,
            size: second.size + 1,
            ..second.clone()
        },
    ];
    for (case, size, chunks, message) in [
        ("order", size, swapped, "content hash mismatch"),
        ("length", size, shifted, "chunk corrupted"),
        (
            "truncated",
            first.size,
            vec![first],
            "content hash mismatch",
        ),
    ] {
        let wrong = Hash::of_bytes(case.as_bytes());
        fixture.import(&layout(wrong, size, chunks), wrong);
        let errors = fixture.check();
        assert!(
            errors
                .iter()
                .any(|error| error.contains(&wrong.to_hex()) && error.contains(message)),
            "{case}: {errors:?}"
        );
    }
    assert_eq!(fixture.check().len(), 3);

    let framed = repo.chunks().chunk_path(&second.hash);
    fs::write(&framed, b"\x07unknown frame").unwrap();
    let errors = fixture.check();
    assert!(errors
        .iter()
        .any(|error| error.starts_with(&format!("layout {good}"))));
    assert!(errors
        .iter()
        .any(|error| error.starts_with(&format!("chunk {}", second.hash))));
}

#[test]
fn delta_failures_name_each_sibling_and_oversized_output_is_refused_first() {
    let fixture = Fixture::new();
    let deltas = fixture.polymesh();
    let mut oversized = fixture.layout(&deltas["faces"].content_hash);
    oversized["size_bytes"] = json!(1_u64 << 60);
    let large = Hash::of_bytes(b"oversized");
    fixture.import(&oversized, large);
    let errors = fixture.check();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains(&large.to_hex()), "{errors:?}");
    assert!(
        errors[0].contains("insufficient scratch space"),
        "{errors:?}"
    );

    let faces = fixture.layout(&deltas["faces"].content_hash);
    let patch = faces["chunks"].as_array().unwrap().last().unwrap()["hash"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = fixture
        .repo
        .chunks()
        .chunk_path(&Hash::from_hex(&patch).unwrap());
    let mut framed = fs::read(&path).unwrap();
    let middle = framed.len() / 2;
    framed[middle] ^= 0xff;
    fs::write(&path, framed).unwrap();
    let errors = fixture.check();
    for role in ["faces", "owner", "neighbour"] {
        let label = format!("layout {}", deltas[role].content_hash);
        assert!(
            errors.iter().any(|error| error.starts_with(&label)),
            "{role}: {errors:?}"
        );
    }
    let points = format!("layout {}", deltas["points"].content_hash);
    assert!(!errors.iter().any(|error| error.starts_with(&points)));
    assert!(errors
        .iter()
        .any(|error| error.starts_with(&format!("chunk {patch}"))));
}
