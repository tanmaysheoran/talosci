use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use talos_core::cas::{
    ChunkSink, ChunkSource, Hash, Layout, LayoutBody, ENCODING_POLYMESH_DELTA_V1,
};
use talos_core::mesh::decode_layout_to_file;
use talos_core::objects::{ActorType, ArtifactKind, Hydration};
use talos_core::repo::{AddOptions, AddedFileReport, TalosRepo};

const MESH: &str = "case/constant/polyMesh";
const DELTA_FILES: [&str; 4] = ["points", "faces", "owner", "neighbour"];
const CELLS: usize = 12_000;
type MeshFiles = BTreeMap<&'static str, Vec<u8>>;

fn foam(name: &str, class: &str, revision: u32, payload: &[u8]) -> Vec<u8> {
    let format = if name == "boundary" {
        "ascii"
    } else {
        "binary"
    };
    let mut output = format!(
        "/* OpenFOAM fixture: revision {revision} */\r\nFoamFile {{
          version 2.0; format {format}; class {class};\n\
          arch \"LSB;label=32;scalar=64\"; location \"constant/polyMesh\"; object {name};\n}}\n"
    )
    .into_bytes();
    output.extend_from_slice(payload);
    output.extend_from_slice(b"\n// end of file\n");
    output
}

fn append_labels(out: &mut Vec<u8>, labels: &[u32]) {
    out.extend_from_slice(format!("{}\n(", labels.len()).as_bytes());
    out.extend(labels.iter().flat_map(|label| label.to_le_bytes()));
    out.push(b')');
}

/// A connected strip of tetrahedra. Each revision adds a terminal tetrahedron,
/// perturbs some coordinates, and renumbers the cells and points independently.
fn make_mesh(cells: usize, revision: u32) -> MeshFiles {
    let cells = cells + revision as usize;
    let point_count = cells + 3;
    let mut point_order: Vec<_> = (0..point_count).collect();
    let mut cell_ids: Vec<_> = (0..cells as u32).collect();
    if revision != 0 {
        let mut renumbering = ChaCha8Rng::seed_from_u64(900 + u64::from(revision));
        point_order.shuffle(&mut renumbering);
        cell_ids.shuffle(&mut renumbering);
    }
    let mut point_ids = vec![0; point_count];
    let mut jitter = ChaCha8Rng::seed_from_u64(42);
    let original_points: Vec<_> = (0..point_count)
        .map(|i| {
            let motion = if i % 257 == 0 {
                f64::from(revision) * 1e-7
            } else {
                0.0
            };
            [
                i as f64 * 0.02 + jitter.gen_range(-0.002..0.002) + motion,
                (i % 4 % 2) as f64 + jitter.gen_range(-0.2..0.2),
                (i % 4 / 2) as f64 + jitter.gen_range(-0.2..0.2),
            ]
        })
        .collect();
    let mut points = format!("{point_count}\n(").into_bytes();
    for (new_id, old_id) in point_order.into_iter().enumerate() {
        point_ids[old_id] = new_id as u32;
        for coordinate in original_points[old_id] {
            points.extend_from_slice(&coordinate.to_le_bytes());
        }
    }
    points.push(b')');

    let mut labels = Vec::new();
    let mut owners = Vec::new();
    let mut neighbours = Vec::new();
    let mut add_face = |mut vertices: [usize; 3], cell: usize, next: Option<usize>| {
        let mut owner = cell_ids[cell];
        if let Some(next) = next {
            let mut neighbour = cell_ids[next];
            if owner > neighbour {
                std::mem::swap(&mut owner, &mut neighbour);
                vertices.reverse();
            }
            neighbours.push(neighbour);
        }
        vertices.rotate_left(revision as usize % 3);
        labels.extend(vertices.map(|vertex| point_ids[vertex]));
        owners.push(owner);
    };
    for cell in 0..cells - 1 {
        add_face([cell + 1, cell + 2, cell + 3], cell, Some(cell + 1));
    }
    add_face([0, 2, 1], 0, None);
    for cell in 0..cells {
        add_face([cell, cell + 1, cell + 3], cell, None);
        add_face([cell, cell + 3, cell + 2], cell, None);
    }
    add_face([cells, cells + 1, cells + 2], cells - 1, None);

    let mut faces = Vec::new();
    let offsets: Vec<_> = (0..=owners.len() as u32).map(|face| face * 3).collect();
    append_labels(&mut faces, &offsets);
    faces.extend_from_slice(b"\r\n/* vertex labels */\n");
    append_labels(&mut faces, &labels);
    let mut owner = Vec::new();
    append_labels(&mut owner, &owners);
    let mut neighbour = Vec::new();
    append_labels(&mut neighbour, &neighbours);
    let boundary = format!(
        "1\n(wall {{ type wall; startFace {}; nFaces {}; }})",
        neighbours.len(),
        owners.len() - neighbours.len()
    );
    let owner = foam("owner", "labelList", revision, &owner);
    let neighbour = foam("neighbour", "labelList", revision, &neighbour);
    let mut faces = foam("faces", "faceCompactList", revision, &faces);
    if revision == 1 {
        let first_eager = Hash::of_bytes(&owner).min(Hash::of_bytes(&neighbour));
        while Hash::of_bytes(&faces) >= first_eager {
            faces.push(b'\n');
        }
    }
    BTreeMap::from([
        ("points", foam("points", "vectorField", revision, &points)),
        ("faces", faces),
        ("owner", owner),
        ("neighbour", neighbour),
        (
            "boundary",
            foam(
                "boundary",
                "polyBoundaryMesh",
                revision,
                boundary.as_bytes(),
            ),
        ),
        (
            "cellZones",
            format!("// raw zone file for revision {revision}\n0()\n").into_bytes(),
        ),
    ])
}

fn write_mesh(repo: &TalosRepo, files: &MeshFiles) {
    let dir = repo.root().join(MESH);
    fs::create_dir_all(&dir).unwrap();
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes).unwrap();
    }
}

fn commit(repo: &TalosRepo, message: &str) -> Hash {
    repo.commit(
        message,
        Some("Fixture"),
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap()
}

fn add_mesh(repo: &TalosRepo) -> Vec<AddedFileReport> {
    repo.add(&[MESH.into()], &AddOptions::default()).unwrap()
}

fn assert_raw(reports: &[AddedFileReport]) {
    assert!(!reports.is_empty());
    assert!(
        reports.iter().all(|report| report.encoding == "raw-cdc"),
        "{reports:?}"
    );
}

fn configure(root: &Path, lazy_threshold_bytes: Option<u64>) -> TalosRepo {
    let config_path = root.join(".talos/config.toml");
    let mut config = talos_core::repo::config::RepoConfig::load(&config_path).unwrap();
    config.codec.polymesh_delta = true;
    if let Some(threshold) = lazy_threshold_bytes {
        config.repo.lazy_threshold_bytes = threshold;
    }
    config.save(&config_path).unwrap();
    let repo = TalosRepo::open(root).unwrap();
    assert!(repo.config().codec.polymesh_delta);
    repo
}

fn without_workspace_mesh(repo: &TalosRepo) {
    fs::remove_dir_all(repo.root().join(MESH)).unwrap();
}

fn assert_workspace(repo: &TalosRepo, expected: &MeshFiles) {
    for (name, bytes) in expected {
        assert_eq!(
            &fs::read(repo.root().join(MESH).join(name)).unwrap(),
            bytes,
            "{name}"
        );
    }
}

#[test]
fn deltas_roundtrip_across_checkpoints_gc_and_fresh_eager_and_lazy_pulls() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let repo = TalosRepo::init(&source, false).unwrap();
    assert!(!repo.config().codec.polymesh_delta);
    let base = make_mesh(CELLS, 0);
    write_mesh(&repo, &base);
    assert_raw(&add_mesh(&repo));
    let first = commit(&repo, "Raw base");
    drop(repo);
    let mut repo = configure(&source, Some(160_000));
    let base_chunks: BTreeSet<_> = repo.chunks().list_all().unwrap().into_iter().collect();

    let target = make_mesh(CELLS, 1);
    write_mesh(&repo, &target);
    let added = add_mesh(&repo);
    let by_name: BTreeMap<_, _> = added
        .iter()
        .map(|report| (report.path.rsplit_once('/').unwrap().1, report))
        .collect();
    let raw_repo = TalosRepo::init(temp.path().join("raw"), true).unwrap();
    write_mesh(&raw_repo, &base);
    assert_raw(&add_mesh(&raw_repo));
    commit(&raw_repo, "Raw base");
    write_mesh(&raw_repo, &target);
    let raw_added = add_mesh(&raw_repo);
    assert_raw(&raw_added);
    let incremental_cost = |repo: &TalosRepo, reports: &[AddedFileReport]| {
        let new_chunks = repo
            .chunks()
            .list_all()
            .unwrap()
            .into_iter()
            .filter(|hash| !base_chunks.contains(hash))
            .map(|hash| repo.chunks().disk_size(&hash).unwrap())
            .sum::<u64>();
        let layouts = reports
            .iter()
            .map(|report| {
                repo.export_raw_blob("layout", &report.content_hash)
                    .unwrap()
                    .len() as u64
            })
            .sum::<u64>();
        new_chunks + layouts
    };
    assert!(incremental_cost(&repo, &added) < incremental_cost(&raw_repo, &raw_added));
    for report in raw_added {
        let name = report.path.rsplit_once('/').unwrap().1;
        assert_eq!(report.artifact_id, by_name[name].artifact_id);
    }
    for (name, bytes) in &target {
        let report = by_name[name];
        let original_hash = Hash::of_bytes(bytes);
        assert_eq!(report.content_hash, original_hash);
        assert_eq!(report.kind, ArtifactKind::MeshOpenFoam);
        let encoding = if DELTA_FILES.contains(name) {
            ENCODING_POLYMESH_DELTA_V1
        } else {
            "raw-cdc"
        };
        assert_eq!(report.encoding, encoding, "{name}: {added:?}");
    }
    let mut topology_refs = None;
    for name in &DELTA_FILES[1..] {
        let layout = repo.load_layout(&by_name[name].content_hash).unwrap();
        let refs = layout.referenced_chunks();
        if let Some(previous) = topology_refs.replace(refs.clone()) {
            assert_eq!(
                previous, refs,
                "all topology outputs must share their patch"
            );
        }
    }
    let mut live_chunks = base_chunks.clone();
    for report in &added {
        live_chunks.extend(
            repo.load_layout(&report.content_hash)
                .unwrap()
                .referenced_chunks(),
        );
    }
    assert_eq!(
        repo.chunks()
            .list_all()
            .unwrap()
            .into_iter()
            .collect::<BTreeSet<_>>(),
        live_chunks
    );
    let second = commit(&repo, "Renumbered mesh with a new cell");
    assert!(add_mesh(&repo).is_empty());
    let inspect = repo.mesh_inspect(&by_name["faces"].path).unwrap();
    assert_eq!(inspect.encoding, ENCODING_POLYMESH_DELTA_V1);
    let layout = repo.load_layout(&by_name["faces"].content_hash).unwrap();
    let LayoutBody::PolyMeshDeltaV1 { ref patch, .. } = layout.body else {
        panic!("expected a topology delta");
    };
    assert_eq!(inspect.total_codec_bytes, Some(patch.size));
    let inspect = repo.mesh_inspect(&by_name["boundary"].path).unwrap();
    assert_eq!(inspect.total_codec_bytes, Some(inspect.size_bytes));
    assert!(repo.mesh_verify(&by_name["points"].path).unwrap().ok);
    assert!(repo.mesh_preview(&by_name["faces"].path, 20).is_err());

    without_workspace_mesh(&repo);
    repo.checkout(&first.to_hex(), false, true).unwrap();
    assert_workspace(&repo, &base);
    repo.checkout("main", false, true).unwrap();
    assert_workspace(&repo, &target);
    assert_eq!(
        repo.read_snapshot_file("main", &by_name["faces"].path)
            .unwrap(),
        target["faces"]
    );

    let third = make_mesh(CELLS, 2);
    write_mesh(&repo, &third);
    let third_added = add_mesh(&repo);
    for report in &third_added {
        let name = report.path.rsplit_once('/').unwrap().1;
        let expected = if DELTA_FILES.contains(&name) {
            ENCODING_POLYMESH_DELTA_V1
        } else {
            "raw-cdc"
        };
        assert_eq!(report.encoding, expected, "consecutive delta {name}");
    }
    let third_faces = repo.load_layout(&Hash::of_bytes(&third["faces"])).unwrap();
    let LayoutBody::PolyMeshDeltaV1 {
        base: third_base, ..
    } = third_faces.body
    else {
        panic!("expected consecutive flat topology delta");
    };
    let LayoutBody::PolyMeshDeltaV1 {
        base: second_base, ..
    } = layout.body
    else {
        panic!("expected second revision topology delta");
    };
    assert_eq!(
        third_base, second_base,
        "consecutive delta must reference R0 raw streams directly"
    );
    let consecutive = commit(&repo, "Consecutive flat delta after a delta");
    without_workspace_mesh(&repo);
    repo.checkout("main", false, true).unwrap();
    assert_workspace(&repo, &third);

    let forced_raw = repo
        .add(
            &[MESH.into()],
            &AddOptions {
                force_raw_cdc: true,
                ..AddOptions::default()
            },
        )
        .unwrap();
    assert_eq!(forced_raw.len(), DELTA_FILES.len());
    assert_raw(&forced_raw);
    assert!(repo.status().unwrap().staged.is_empty());

    let fourth = make_mesh(CELLS, 3);
    write_mesh(&repo, &fourth);
    let fourth_added = add_mesh(&repo);
    for report in &fourth_added {
        let name = report.path.rsplit_once('/').unwrap().1;
        let expected = if DELTA_FILES.contains(&name) {
            ENCODING_POLYMESH_DELTA_V1
        } else {
            "raw-cdc"
        };
        assert_eq!(report.encoding, expected, "post-checkpoint delta {name}");
    }
    let LayoutBody::PolyMeshDeltaV1 {
        base: fourth_base, ..
    } = repo
        .load_layout(&Hash::of_bytes(&fourth["faces"]))
        .unwrap()
        .body
    else {
        panic!("expected post-checkpoint topology delta");
    };
    assert_eq!(fourth_base[0].hash, Hash::of_bytes(&third["points"]));
    let checkpoint = commit(&repo, "Delta anchored to explicit raw checkpoint");
    without_workspace_mesh(&repo);
    repo.checkout("main", false, true).unwrap();
    assert_workspace(&repo, &fourth);
    let _ = consecutive;

    let (_, mut isolated) = repo.get_snapshot(&second.to_hex()).unwrap();
    isolated.parents.clear();
    let root = repo.objects().put(&isolated).unwrap();
    repo.index_imported_snapshot(&root).unwrap();
    repo.set_branch_ref("main", &root).unwrap();
    let orphan = repo.chunks().put(b"orphan unrelated to polyMesh").unwrap();
    repo.gc_with_options(false, true, true, &[]).unwrap();
    assert!(!repo.chunks().exists(&orphan.hash));
    assert!(repo.get_snapshot(&checkpoint.to_hex()).is_err());
    assert!(repo.load_layout(&Hash::of_bytes(&base["points"])).is_err());
    let inventory = repo.collect_sync_inventory("main").unwrap();
    assert_eq!(inventory.snapshots, [root]);
    for hash in topology_refs.unwrap() {
        assert!(inventory.chunks.contains(&hash));
        assert!(repo.chunks().exists(&hash));
    }

    let remote_url = format!("file://{}", temp.path().join("remote").display());
    repo.remote_add("origin", &remote_url, None, None).unwrap();
    assert_eq!(
        repo.push_local_remote("origin", None)
            .unwrap()
            .chunks_transferred,
        inventory.chunks.len()
    );
    without_workspace_mesh(&repo);

    let (eager, _) =
        TalosRepo::clone_local_remote(&remote_url, temp.path().join("eager"), "main", false)
            .unwrap();
    assert_workspace(&eager, &target);
    assert!(!eager.config().codec.polymesh_delta);
    assert!(eager.load_layout(&Hash::of_bytes(&base["points"])).is_err());
    assert_eq!(
        eager.snapshot_tree("main").unwrap(),
        repo.snapshot_tree("main").unwrap()
    );

    let (lazy, transfer) =
        TalosRepo::clone_local_remote(&remote_url, temp.path().join("lazy"), "main", true).unwrap();
    let expected_lazy = [format!("{MESH}/faces"), format!("{MESH}/points")];
    assert_eq!(lazy.status().unwrap().lazy_unhydrated, expected_lazy);
    assert_eq!(by_name["owner"].hydration, Hydration::Eager);
    assert_eq!(by_name["faces"].hydration, Hydration::Lazy);
    assert_eq!(
        fs::read(lazy.root().join(MESH).join("owner")).unwrap(),
        target["owner"]
    );
    assert_eq!(transfer.lazy_chunks_deferred, inventory.lazy_chunks.len());
    assert!(transfer.lazy_chunks_deferred > 0);
    assert!(inventory
        .lazy_chunks
        .iter()
        .all(|hash| !lazy.chunks().exists(hash)));
    assert_eq!(lazy.hydrate(&[]).unwrap(), expected_lazy);
    assert_workspace(&lazy, &target);

    let face = by_name["faces"];
    let mut wrong = eager.load_layout(&face.content_hash).unwrap();
    let dest = eager.root().join(&face.path);
    fs::write(&dest, b"keep me").unwrap();
    wrong.content_hash = Hash::ZERO;
    assert!(decode_layout_to_file(&wrong, eager.chunks(), &dest).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"keep me");
    let patch = *wrong.referenced_chunks().last().unwrap();
    fs::write(eager.chunks().chunk_path(&patch), b"corrupt").unwrap();
    assert!(eager.mesh_verify(&face.path).is_err());
    assert!(eager
        .materialize_artifact_to_path(&face.artifact_id, &face.path)
        .is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"keep me");
    assert!(eager.checkout("main", false, true).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"keep me");
}

#[path = "polymesh_vcs/consecutive.rs"]
mod consecutive;
#[path = "polymesh_vcs/fallback.rs"]
mod fallback;
