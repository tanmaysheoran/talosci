use super::*;

fn coordinates(points: &[[f64; 3]]) -> Vec<u8> {
    points
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

fn foam(points: &[[f64; 3]], note: &str) -> Vec<u8> {
    let mut data = format!(
        "/* {note} */\r\nFoamFile\n{{ class vectorField; object points; format binary; \
         arch \"LSB;label=32;scalar=64\"; }}\n{}\n(",
        points.len()
    )
    .into_bytes();
    data.extend(coordinates(points));
    data.extend_from_slice(b")\r\n// exact trailer\n");
    data
}

fn brute(input: &[[f64; 3]], query: [f64; 3]) -> (u32, bool) {
    let mut best = f64::INFINITY;
    let mut result = (NONE, false);
    for (i, &point) in input.iter().enumerate() {
        let distance = squared(query, point).sqrt();
        if distance < best {
            best = distance;
            result = (i as u32, false);
        } else if distance == best && best.is_finite() {
            result.1 = true;
        }
    }
    result
}

#[test]
fn nearest_and_bounded_reverse_agree_with_3d_oracle() {
    let reference: Vec<_> = (0..431)
        .map(|i| {
            [
                f64::from((i * 19) % 77),
                f64::from((i * 13) % 111),
                f64::from((i * 31) % 41),
            ]
        })
        .chain([[0.0, -0.0, 0.0]])
        .collect();
    let bytes = coordinates(&reference);
    let points = Points(&bytes);
    let tree = Tree::new(points, points.bounds().unwrap());
    let queries = (0..864)
        .map(|i| {
            [
                f64::from((i * 29) % 93) - 4.0,
                f64::from((i * 17) % 121) - 6.0,
                f64::from((i * 11) % 55) - 17.0,
            ]
        })
        .chain(reference.iter().copied());
    for query in queries {
        let expected = brute(&reference, query);
        let hit = tree.nearest(query);
        assert_eq!((hit.label, hit.tied), expected, "{query:?}");
        assert_eq!(
            tree.is_unique(query, hit.label, squared(query, points.at(hit.label))),
            !expected.1
        );
    }
}

#[test]
fn device_reverse_answers_give_the_cpu_pairing() {
    let base_bytes = coordinates(&[
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [1e200, 0.0, 0.0],
    ]);
    let target_bytes = coordinates(&[
        [-3.0, 0.0, 0.0],
        [2.5, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [19.0, 0.0, 0.0],
    ]);
    let (base, target) = (Points(&base_bytes), Points(&target_bytes));
    let tree = Tree::new(target, target.bounds().unwrap());
    // Every pair, so unique, tied, farther and overflowing candidates all appear.
    let candidates: Vec<(u32, u32)> = (0..target.len() as u32)
        .flat_map(|t| (0..base.len() as u32).map(move |b| (t, b)))
        .collect();
    let expected: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|&(t, b)| is_reciprocal(base, target, &tree, t, b))
        .collect();
    assert!(expected.contains(&(1, 1)) && expected.contains(&(4, 3)));
    assert!(!expected.iter().any(|&(t, _)| t == 2 || t == 3));

    let honest = || {
        let (ids, ties) = candidates
            .iter()
            .map(|&(_, b)| {
                let hit = tree.nearest(base.at(b));
                (hit.label, u8::from(hit.tied))
            })
            .unzip();
        Found {
            ids,
            ties,
            xor: Vec::new(),
            zigzag: Vec::new(),
        }
    };
    let pairs = |found| device_pairs(base, target, &tree, &candidates, found);
    assert_eq!(pairs(honest()), Some(expected.clone()));

    // Ambiguous answers are decided on the CPU rather than trusted.
    let mut found = honest();
    for (id, tie) in found.ids.iter().zip(&mut found.ties) {
        *tie = u8::from(*id != NONE);
    }
    assert_eq!(pairs(found), Some(expected.clone()));
    let mut found = honest();
    found.ids.fill(NONE);
    found.ties.fill(0);
    assert_eq!(pairs(found), Some(expected.clone()));
    // A wrong, farther nearest target is rechecked.
    let mut found = honest();
    for (id, &(t, _)) in found.ids.iter_mut().zip(&candidates) {
        if *id != t {
            *id = if t == 0 { 4 } else { 0 };
        }
    }
    assert_eq!(pairs(found), Some(expected));

    // Out-of-range answers are rejected whole.
    let mut found = honest();
    found.ids[0] = target.len() as u32;
    assert!(pairs(found).is_none());
    let mut found = honest();
    found.ties[0] = 2;
    assert!(pairs(found).is_none());
    let mut found = honest();
    found.ids.pop();
    assert!(pairs(found).is_none());
}

#[test]
fn round_trip_and_reciprocity_with_ties_and_signed_zero() {
    let root = tempfile::tempdir().unwrap();
    let [base, target, patch, pairing, output] =
        ["base", "target", "patch", "pairing", "output"].map(|p| root.path().join(p));
    let a = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [8.0, 4.0, 1.0],
        [9.0, 7.0, 1.0],
    ];
    let b = [
        [9.0, 7.0, 1.0],
        [0.5, 0.0, 0.0],
        [-0.0, 0.0, -0.0],
        [0.1, 0.0, 0.0],
        [8.0, 4.0, 1.0],
        [8.0, 4.0, 1.0],
        [50.0, -80.0, 99.0],
    ];
    let original = foam(&b, "target note");
    fs::write(&base, foam(&a, "base")).unwrap();
    fs::write(&target, &original).unwrap();
    encode(&base, &target, &patch, &pairing, root.path()).unwrap();
    let actual: Vec<_> = fs::read(&pairing)
        .unwrap()
        .chunks_exact(4)
        .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
        .collect();
    let expected: Vec<_> = b
        .iter()
        .enumerate()
        .map(|(i, &query)| {
            let (j, tied) = brute(&a, query);
            if !tied && j != NONE && brute(&b, a[j as usize]) == (i as u32, false) {
                j
            } else {
                NONE
            }
        })
        .collect();
    assert_eq!(actual, expected);

    // The decoder has no dependency on either the original target or the pairing.
    fs::remove_file(&target).unwrap();
    fs::remove_file(&pairing).unwrap();
    decode(&base, &patch, &output).unwrap();
    assert_eq!(fs::read(&output).unwrap(), original);
    assert!(decode(&base, &patch, &output).is_err());
}

#[test]
fn reverse_considers_targets_whose_nearest_base_is_elsewhere() {
    let root = tempfile::tempdir().unwrap();
    let [base, target, patch, pairing] =
        ["base", "target", "patch", "pairing"].map(|p| root.path().join(p));
    fs::write(&base, foam(&[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]], "base")).unwrap();
    fs::write(
        &target,
        foam(&[[-3.0, 0.0, 0.0], [2.5, 0.0, 0.0]], "target"),
    )
    .unwrap();
    encode(&base, &target, &patch, &pairing, root.path()).unwrap();
    assert_eq!(
        fs::read(pairing).unwrap(),
        [NONE, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>()
    );
}

#[test]
fn block_boundary_and_overflow_distance_preserve_bytes() {
    let root = tempfile::tempdir().unwrap();
    let [base, target, patch, pairing, output] =
        ["base", "target", "patch", "pairing", "output"].map(|p| root.path().join(p));
    let mut points = vec![[5.0, 0.0, 0.0]; BLOCK + 2];
    points[0] = [-0.0, 0.0, 0.0];
    points[BLOCK] = [10.0, 0.0, 0.0];
    points[BLOCK + 1] = [1e200, 0.0, 0.0];
    fs::write(&base, foam(&[[10.0, 0.0, 0.0], [0.0, 0.0, 0.0]], "base")).unwrap();
    let original = foam(&points, "target");
    fs::write(&target, &original).unwrap();

    encode(&base, &target, &patch, &pairing, root.path()).unwrap();
    let paired = fs::read(pairing).unwrap();
    assert_eq!(map_get(&paired, 0), 1);
    assert_eq!(map_get(&paired, BLOCK - 1), NONE);
    assert_eq!(map_get(&paired, BLOCK), 0);
    assert_eq!(map_get(&paired, BLOCK + 1), NONE);
    decode(&base, &patch, &output).unwrap();
    assert_eq!(fs::read(output).unwrap(), original);

    let expected = (original.len() as u64, blake3::hash(&original));
    verify(&base, &patch, expected).unwrap();
    assert!(verify(&base, &patch, (expected.0 + 1, expected.1)).is_err());
    assert!(verify(&base, &patch, (expected.0, blake3::hash(b"other"))).is_err());

    // Skipping the pairing must not change the patch.
    let unpaired = root.path().join("unpaired");
    encode_patch(&base, &target, &unpaired, None, root.path(), Some(false)).unwrap();
    assert_eq!(fs::read(unpaired).unwrap(), fs::read(patch).unwrap());
}

#[test]
fn trial_decode_rejects_wrong_base_and_damaged_patches() {
    let root = tempfile::tempdir().unwrap();
    let [base, target, patch, wrong] =
        ["base", "target", "patch", "wrong"].map(|p| root.path().join(p));
    fs::write(&base, foam(&[[1.0, 2.0, 3.0]], "base")).unwrap();
    fs::write(&wrong, foam(&[[1.0, 2.0, 3.0]], "fake")).unwrap();
    let original = foam(&[[1.0, 2.0, 3.5]], "target");
    fs::write(&target, &original).unwrap();
    encode_patch(&base, &target, &patch, None, root.path(), None).unwrap();
    let expected = (original.len() as u64, blake3::hash(&original));
    verify(&base, &patch, expected).unwrap();
    assert!(verify(&wrong, &patch, expected).is_err());

    let good = fs::read(&patch).unwrap();
    let mut damaged_trailer = good.clone();
    *damaged_trailer.last_mut().unwrap() ^= 1;
    let mut trailing = good.clone();
    trailing.push(0);
    // A forged target hash under a valid patch checksum must also fail.
    let mut forged = good.clone();
    forged[8 + 40 + 8] ^= 1;
    let end = forged.len() - 32;
    let checksum = blake3::hash(&forged[..end]);
    forged[end..].copy_from_slice(checksum.as_bytes());
    for bytes in [
        damaged_trailer,
        trailing,
        forged,
        good[..good.len() - 1].to_vec(),
    ] {
        fs::write(&patch, bytes).unwrap();
        assert!(verify(&base, &patch, expected).is_err());
    }
}

#[test]
fn wrong_parent_and_damaged_patches_do_not_publish() {
    let root = tempfile::tempdir().unwrap();
    let [base, target, patch, pairing, output, wrong, broken] = [
        "base", "target", "patch", "pairing", "out", "wrong", "broken",
    ]
    .map(|p| root.path().join(p));
    fs::write(&base, foam(&[], "base")).unwrap();
    fs::write(&wrong, foam(&[], "fake")).unwrap();
    let original = foam(&[[1.0, 2.0, 3.0]], "target");
    fs::write(&target, &original).unwrap();
    encode(&base, &target, &patch, &pairing, root.path()).unwrap();
    assert_eq!(fs::read(pairing).unwrap(), NONE.to_le_bytes());
    assert!(decode(&wrong, &patch, &output).is_err());
    assert!(!output.exists());
    let mut bytes = fs::read(&patch).unwrap();
    bytes.push(42);
    fs::write(&broken, &bytes).unwrap();
    assert!(decode(&base, &broken, &output).is_err());
    bytes.pop();
    bytes[107] ^= 1;
    fs::write(&broken, &bytes).unwrap();
    assert!(decode(&base, &broken, &output).is_err());
    fs::write(&broken, &bytes[..bytes.len() - 60]).unwrap();
    assert!(decode(&base, &broken, &output).is_err());
    assert!(!output.exists());
    decode(&base, &patch, &output).unwrap();
    assert_eq!(fs::read(output).unwrap(), original);
}
