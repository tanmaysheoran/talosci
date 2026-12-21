use std::sync::Mutex;

use super::*;

pub(crate) fn pool(threads: usize) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
}

fn write_foam(dir: &Path, object: &str, class: &str, body: &[u8]) {
    let mut file =
        format!("FoamFile {{ format binary; class {class}; object {object}; }}\n").into_bytes();
    file.extend_from_slice(body);
    fs::write(dir.join(object), file).unwrap();
}

fn list(words: &[u32]) -> Vec<u8> {
    let mut bytes = format!("{}(", words.len()).into_bytes();
    bytes.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    bytes.push(b')');
    bytes
}

/// Write and open a mesh whose boundary is split between a wall and the deflector.
pub(crate) fn mesh(
    dir: &Path,
    polygons: &[Vec<u32>],
    n_points: usize,
    owners: &[u32],
    neighbours: &[u32],
) -> Mesh {
    fs::create_dir(dir).unwrap();
    let mut points = format!("{n_points}(").into_bytes();
    points.resize(points.len() + 24 * n_points, 0);
    points.push(b')');
    write_foam(dir, "points", "vectorField", &points);
    let mut offsets = vec![0];
    let mut labels = Vec::new();
    for ring in polygons {
        labels.extend_from_slice(ring);
        offsets.push(labels.len() as u32);
    }
    let mut faces = list(&offsets);
    faces.extend(list(&labels));
    write_foam(dir, "faces", "faceCompactList", &faces);
    let (internal, n) = (neighbours.len(), polygons.len());
    let middle = (internal + n) / 2;
    let boundary = format!(
        "2(wall {{ startFace {internal}; nFaces {}; }} \
         {DEFLECTOR} {{ startFace {middle}; nFaces {}; }})",
        middle - internal,
        n - middle
    );
    write_foam(dir, "boundary", "polyBoundaryMesh", boundary.as_bytes());
    write_foam(dir, "owner", "labelList", &list(owners));
    write_foam(dir, "neighbour", "labelList", &list(neighbours));
    Mesh::open(dir).unwrap()
}

fn canonical(ring: &[u32]) -> (Vec<u8>, bool) {
    let mut bytes = Vec::new();
    let reversed = canonical_cycle(ring, &mut bytes);
    (bytes, reversed)
}

#[test]
fn cycles_allow_rotation_and_reversal_but_not_arbitrary_permutation() {
    let (cycle, winding) = canonical(&[9, 2, 7, 5]);
    assert_eq!((cycle.clone(), winding), canonical(&[7, 5, 9, 2]));
    assert_eq!((cycle.clone(), !winding), canonical(&[5, 7, 2, 9]));
    assert_ne!(cycle, canonical(&[9, 2, 5, 7]).0);
}

#[test]
fn polygon_checks_raw_labels_even_if_not_paired() {
    let bytes = |values: &[u32]| {
        values
            .iter()
            .flat_map(|&v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let map = bytes(&[3, NONE, 5]);
    let classes = [0, UNPAIRED, 4];
    let map = Some((map.as_slice(), Some(classes.as_slice())));
    let mut ring = Vec::new();
    let mut scratch = Vec::new();
    assert_eq!(
        polygon(&bytes(&[0, 1, 2]), 3, map, &mut ring, &mut scratch).unwrap(),
        None
    );
    assert!(polygon(&bytes(&[1, 2, 3]), 3, map, &mut ring, &mut scratch).is_err());
    assert!(polygon(&bytes(&[0, 1, 0]), 3, map, &mut ring, &mut scratch).is_err());
}

#[test]
fn colliding_hashes_group_only_identical_cycles_with_any_worker_count() {
    const K: u32 = 64;
    let mut bytes = Vec::new();
    let mut put = |face: u32, flags: u32, cycle: &[u32]| {
        bytes.extend_from_slice(&face.to_le_bytes());
        bytes.extend_from_slice(&(((cycle.len() as u32) << 2) | flags).to_le_bytes());
        bytes.extend(cycle.iter().flat_map(|label| label.to_le_bytes()));
    };
    for k in 0..K {
        put(10 + k, TARGET_FLAG, &[100 + k, 200 + k, 300 + k]);
        put(10 + K - 1 - k, 0, &[100 + k, 200 + k, 300 + k]);
    }
    put(0, 0, &[1, 2, 3]);
    put(7, TARGET_FLAG | REVERSE_FLAG, &[1, 2, 3]);
    put(1, 0, &[1, 2, 3, 4]);
    put(3, TARGET_FLAG, &[1, 2, 3, 4]);
    put(2, 0, &[1, 3, 2]);
    put(4, TARGET_FLAG, &[1, 3, 2]);
    put(5, TARGET_FLAG, &[1, 3, 2]);
    put(3, 0, &[5, 6, 7]);
    put(4, 0, &[5, 6, 7]);
    put(6, TARGET_FLAG, &[5, 6, 7]);
    put(0, TARGET_FLAG, &[9, 10, 11]);
    let mut expected = vec![NONE; 10 + K as usize];
    expected[7] = 0;
    expected[3] = 1;
    for k in 0..K {
        expected[(10 + k) as usize] = 10 + K - 1 - k;
    }
    let keys: [fn(&[u8]) -> u64; 2] = [fingerprint, |_| 0];
    for key in keys {
        for threads in [1, 4] {
            let map = pool(threads).install(|| {
                let mut records = sorted_records(&bytes, key).unwrap();
                let mut map = vec![NONE; expected.len()];
                match_bucket(&bytes, &mut records, &mut map, None);
                map
            });
            assert_eq!(map, expected, "threads={threads}");
        }
    }
}

#[test]
fn parallel_partition_and_matching_equal_one_worker() {
    const N: usize = 601;
    let points = N + 4;
    let flip = |label: u32| (points - 1) as u32 - label;
    let pair = |label: u32| if label == 50 { NONE } else { flip(label) };
    let mut base_faces: Vec<Vec<u32>> = (0..N as u32)
        .map(|face| (face..face + 3 + (face & 1)).collect())
        .collect();
    base_faces[N - 1] = base_faces[N - 3].clone();
    let mut target_faces: Vec<Vec<u32>> = (0..N)
        .map(|face| {
            let mut ring: Vec<u32> = base_faces[face * 5 % N]
                .iter()
                .map(|&label| flip(label))
                .collect();
            let rotation = face % ring.len();
            ring.rotate_left(rotation);
            if face % 2 == 0 {
                ring.reverse();
            }
            ring
        })
        .collect();
    target_faces[1] = target_faces[0].clone();
    let cells = |internal: u32| -> (Vec<u32>, Vec<u32>) {
        (
            (0..N as u32).map(|face| face / 2).collect(),
            (0..internal).map(|face| face / 2 + 1).collect(),
        )
    };
    let tmp = tempfile::tempdir().unwrap();
    let (owners, neighbours) = cells(200);
    let base = mesh(
        &tmp.path().join("base"),
        &base_faces,
        points,
        &owners,
        &neighbours,
    );
    let (owners, neighbours) = cells(300);
    let open = |name: &str, faces: &[Vec<u32>]| {
        mesh(&tmp.path().join(name), faces, points, &owners, &neighbours)
    };
    let vertex_map: Vec<u8> = (0..points as u32)
        .flat_map(|label| pair(label).to_le_bytes())
        .collect();
    let classes: Vec<u8> = (0..points)
        .map(|label| {
            if label == 50 {
                UNPAIRED
            } else {
                (label % 6) as u8
            }
        })
        .collect();
    let run = |threads: usize, target: &Mesh| {
        let lines = Mutex::new(Vec::new());
        let result = pool(threads).install(|| {
            let report = |line: &str| {
                if !line.ends_with('s') {
                    lines.lock().unwrap().push(line.to_owned());
                }
            };
            match_faces(
                &base,
                target,
                &vertex_map,
                classes.clone(),
                tmp.path(),
                &report,
            )
        });
        (result, lines.into_inner().unwrap())
    };

    let target = open("target", &target_faces);
    let (result, lines) = run(1, &target);
    let (face_map, face_classes) = result.unwrap();
    assert_eq!(
        (face_map[0], face_map[1], face_map[2], face_classes[2]),
        (NONE, NONE, 10, 5)
    );
    let duplicates = "base_keys=1 base_faces=2 eligible_target_keys=2 eligible_target_faces=4";
    assert!(
        lines.iter().any(|line| line.contains(duplicates)),
        "{lines:?}"
    );
    for threads in [2, 4] {
        let (result, parallel_lines) = run(threads, &target);
        assert_eq!(result.unwrap(), (face_map.clone(), face_classes.clone()));
        assert_eq!(parallel_lines, lines);
    }

    let mut broken = target_faces;
    broken[300][0] = points as u32 + 1;
    broken[310][1] = points as u32 + 7;
    let broken = open("broken", &broken);
    for threads in [1, 4] {
        let error = run(threads, &broken).0.unwrap_err().to_string();
        assert!(
            error.starts_with("target: face 300: invalid vertex label"),
            "{error}"
        );
    }
}
