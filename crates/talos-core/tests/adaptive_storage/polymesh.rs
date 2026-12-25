use super::*;

const MESH: &str = "case/constant/polyMesh";
const CELLS: usize = 12_000;

fn foam(name: &str, class: &str, payload: &[u8]) -> Vec<u8> {
    let format = if name == "boundary" {
        "ascii"
    } else {
        "binary"
    };
    let header = format!(
        "FoamFile {{ version 2.0; format {format}; class {class}; \
         arch \"LSB;label=32;scalar=64\"; location \"constant/polyMesh\"; object {name}; }}\n"
    );
    [header.as_bytes(), payload, b"\n"].concat()
}

fn list(count: usize, values: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    let mut out = format!("{count}\n(").into_bytes();
    out.extend(values.into_iter().flatten());
    out.push(b')');
    out
}

fn labels(values: &[usize]) -> Vec<u8> {
    let word = |&v: &usize| (v as u32).to_le_bytes().to_vec();
    list(values.len(), values.iter().map(word))
}

/// A strip of tetrahedra whose every 257th point moves slightly with `motion`.
fn strip(motion: f64) -> [(&'static str, Vec<u8>); 5] {
    let coordinates = noise(5, (CELLS + 3) * 4);
    let points = (0..CELLS + 3).map(|i| {
        let jitter = |k: usize| f64::from(coordinates[i * 4 + k]) / 1_000.0;
        let shift = if i % 257 == 0 { motion } else { 0.0 };
        [
            i as f64 * 0.5 + jitter(0) + shift,
            (i % 4 % 2) as f64 + jitter(1) + jitter(3) / 7.0,
            (i % 4 / 2) as f64 + jitter(2),
        ]
        .map(f64::to_le_bytes)
        .concat()
    });
    let (mut faces, mut owner) = (Vec::new(), Vec::new());
    let mut face = |vertices: [usize; 3], cell| {
        faces.extend(vertices);
        owner.push(cell);
    };
    (0..CELLS - 1).for_each(|c| face([c + 1, c + 2, c + 3], c));
    face([0, 2, 1], 0);
    for c in 0..CELLS {
        face([c, c + 1, c + 3], c);
        face([c, c + 3, c + 2], c);
    }
    face([CELLS, CELLS + 1, CELLS + 2], CELLS - 1);
    let inner = CELLS - 1;
    let offsets: Vec<_> = (0..=owner.len()).map(|i| i * 3).collect();
    let boundary = format!(
        "1\n(wall {{ type wall; startFace {inner}; nFaces {}; }})",
        owner.len() - inner
    );
    let neighbour: Vec<_> = (1..CELLS).collect();
    let topology = [labels(&offsets), labels(&faces)].join(&b'\n');
    [
        (
            "points",
            foam("points", "vectorField", &list(CELLS + 3, points)),
        ),
        ("faces", foam("faces", "faceCompactList", &topology)),
        ("owner", foam("owner", "labelList", &labels(&owner))),
        (
            "neighbour",
            foam("neighbour", "labelList", &labels(&neighbour)),
        ),
        (
            "boundary",
            foam("boundary", "polyBoundaryMesh", boundary.as_bytes()),
        ),
    ]
}

#[test]
fn grouped_mesh_plans_are_the_same_with_adaptive_storage() {
    let run = |enabled: bool, force: bool| {
        let temp = tempfile::tempdir().unwrap();
        let repo = repo(temp.path(), |config| {
            config.codec.adaptive = Some(enabled);
            config.codec.polymesh_delta = true;
        });
        fs::create_dir_all(repo.root().join(MESH)).unwrap();
        let mut layouts = Vec::new();
        for motion in [0.0, 1e-7] {
            let files = strip(motion);
            for (name, bytes) in &files {
                fs::write(repo.root().join(MESH).join(name), bytes).unwrap();
            }
            let opts = AddOptions {
                force_raw_cdc: force,
                ..AddOptions::default()
            };
            for report in repo.add(&[MESH.into()], &opts).unwrap() {
                let restored = repo.read_artifact_bytes(&report.artifact_id).unwrap();
                assert!(files.iter().any(|(name, bytes)| {
                    report.path.ends_with(&format!("/{name}")) && &restored == bytes
                }));
                let layout = repo.load_layout(&report.content_hash).unwrap();
                layouts.push((report.path, report.encoding, layout));
            }
            commit(&repo);
        }
        layouts
    };
    let grouped = run(true, false);
    assert_eq!(grouped, run(false, false));
    assert!(grouped
        .iter()
        .any(|(_, encoding, _)| encoding == "polymesh-delta-v1"));
    let forced = run(true, true);
    assert!(forced.iter().all(|(_, encoding, _)| encoding == "raw-cdc"));
}
