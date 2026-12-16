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
