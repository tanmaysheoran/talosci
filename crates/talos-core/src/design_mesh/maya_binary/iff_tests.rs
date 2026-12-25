use super::iff::{parse_chunks, parse_root};

fn wide_chunk(tag: &[u8; 4], padding: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_vec();
    bytes.extend_from_slice(&padding);
    bytes.extend_from_slice(&(body.len() as u64).to_be_bytes());
    bytes.extend_from_slice(body);
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    bytes
}

#[test]
fn arbitrary_for8_padding_keeps_geometry_and_bad_lengths_fail() {
    let expected = super::scene(&saved_mesh_scene([0; 4])).unwrap();
    let actual = super::scene(&saved_mesh_scene([0x12, 0x34, 0x56, 0x78])).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual["objects"][0]["triangle_count"], 12);
    assert_eq!(actual["objects"][0]["properties"]["source_vertices"], 8);
    assert_eq!(actual["objects"][0]["properties"]["source_faces"], 6);
    let positions = actual["geometry"]["positions"].as_array().unwrap();
    assert_eq!(positions.len(), 24);
    assert_eq!(
        positions
            .iter()
            .filter_map(|value| value.as_f64())
            .fold(f64::INFINITY, f64::min),
        -0.5
    );
    assert_eq!(
        positions
            .iter()
            .filter_map(|value| value.as_f64())
            .fold(f64::NEG_INFINITY, f64::max),
        0.5
    );

    let mut invalid = saved_mesh_scene([0x87, 0x65, 0x43, 0x21]);
    invalid[8..16].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(super::scene(&invalid).is_err());

    let padded = saved_mesh_scene([0xa5; 4]);
    let (body, wide) = parse_root(&padded).unwrap();
    let chunks = parse_chunks(body, wide, &mut 0).unwrap();
    assert!(chunks.iter().any(|chunk| chunk.group().is_some()));
}

#[test]
fn cached_input_requires_no_upstream_mesh_or_tweak_connection() {
    let cached = super::scene(&saved_mesh_scene_variant(
        [0; 4], b"ci", None, false, false, false,
    ))
    .unwrap();
    assert_eq!(cached["objects"][0]["triangle_count"], 12);

    for destination in ["savedShape.i", "savedShape.pt[0].px"] {
        let error = super::scene(&saved_mesh_scene_variant(
            [0; 4],
            b"ci",
            Some(destination),
            false,
            false,
            false,
        ))
        .err()
        .unwrap()
        .to_string();
        assert!(
            error.contains("without supported final stored topology"),
            "{destination}: {error}"
        );
    }
    let error = super::scene(&saved_mesh_scene_variant(
        [0; 4], b"ci", None, false, true, false,
    ))
    .err()
    .unwrap()
    .to_string();
    assert!(error.contains("without supported final stored topology"));

    for cwfl_in_shape in [false, true] {
        let error = super::scene(&saved_mesh_scene_variant(
            [0; 4],
            b"ci",
            Some("savedShape.i"),
            false,
            false,
            cwfl_in_shape,
        ))
        .err()
        .unwrap()
        .to_string();
        assert!(
            error.contains("without supported final stored topology"),
            "bare CWFL inside shape={cwfl_in_shape}: {error}"
        );
    }
}

#[test]
fn omitted_cached_history_is_reported_without_dropping_other_shapes() {
    let value = super::scene(&saved_mesh_scene_variant(
        [0; 4],
        b"o",
        Some("historyShape.i"),
        true,
        false,
        false,
    ))
    .unwrap();
    assert_eq!(value["objects"].as_array().unwrap().len(), 1);
    assert_eq!(value["objects"][0]["triangle_count"], 12);
    assert!(value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning
            .as_str()
            .unwrap()
            .contains("without supported final stored topology")));
}

fn saved_mesh_scene(padding: [u8; 4]) -> Vec<u8> {
    saved_mesh_scene_variant(padding, b"o", None, false, false, false)
}

fn saved_mesh_scene_variant(
    padding: [u8; 4],
    attr: &[u8],
    history_input: Option<&str>,
    add_cached_shape: bool,
    tweak_data: bool,
    cwfl_in_shape: bool,
) -> Vec<u8> {
    let vertices = [
        [-0.5f32, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [-0.5, 0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
    ];
    let edges = [
        (0u32, 1u32),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (2, 4),
        (3, 5),
        (4, 6),
        (5, 7),
        (6, 0),
        (7, 1),
    ];
    let refs = [
        0u32,
        5,
        0x8000_0001,
        0xe000_0004,
        1,
        7,
        0x8000_0002,
        0xe000_0006,
        2,
        9,
        0x8000_0003,
        0xe000_0008,
        3,
        11,
        0x8000_0000,
        0xe000_000a,
        0x8000_000b,
        0x8000_0009,
        0x8000_0007,
        0xe000_0005,
        10,
        4,
        6,
        0x6000_0008,
    ];
    let mut mesh = attr.to_vec();
    mesh.extend_from_slice(&[0, 0x20]);
    push_count(&mut mesh, vertices.len() * 3);
    mesh.extend(
        vertices
            .iter()
            .flatten()
            .flat_map(|value| value.to_be_bytes()),
    );
    push_count(&mut mesh, edges.len() * 2);
    for (a, b) in edges {
        mesh.extend_from_slice(&(a | 0x8000_0000).to_be_bytes());
        mesh.extend_from_slice(&b.to_be_bytes());
    }
    push_count(&mut mesh, refs.len());
    mesh.extend(refs.iter().flat_map(|value| value.to_be_bytes()));

    let data = wide_chunk(b"MESH", [0; 4], &mesh);
    let create = wide_chunk(b"CREA", [0; 4], b"\0savedShape\0");
    let mut shape_chunks = vec![create, data];
    if tweak_data {
        let mut points = b"FLT3".to_vec();
        points.extend([0.0f32; 3].iter().flat_map(|value| value.to_be_bytes()));
        shape_chunks.push(wide_chunk(b"PNTS", [0; 4], &points));
    }
    if cwfl_in_shape {
        if let Some(destination) = history_input {
            shape_chunks.push(cwfl_chunk(padding, destination));
        }
    }
    let shape = wide_group(b"DMSH", &shape_chunks, padding);
    let mut shapes = vec![shape];
    if add_cached_shape {
        let mut cached_mesh = b"ci\0\x20".to_vec();
        cached_mesh.extend_from_slice(&mesh[attr.len() + 2..]);
        let create = wide_chunk(b"CREA", [0; 4], b"\0historyShape\0");
        let data = wide_chunk(b"MESH", [0; 4], &cached_mesh);
        shapes.push(wide_group(b"DMSH", &[create, data], padding));
    }
    let header = wide_group(
        b"HEAD",
        &[
            wide_chunk(b"VERS", [0; 4], b"2020"),
            wide_chunk(b"LUNI", [0; 4], b"cm"),
            wide_chunk(b"AUNI", [0; 4], b"deg"),
        ],
        padding,
    );
    let mut children = vec![header];
    children.extend(shapes);
    if let Some(destination) = history_input {
        if !cwfl_in_shape {
            children.push(cwfl_chunk(padding, destination));
        }
    }
    wide_group(b"Maya", &children, padding)
}

fn cwfl_chunk(padding: [u8; 4], destination: &str) -> Vec<u8> {
    let mut record = vec![0];
    record.extend_from_slice(b"unknownHistoryNode.out\0");
    record.extend_from_slice(destination.as_bytes());
    record.push(0);
    wide_chunk(b"CWFL", padding, &record)
}

fn push_count(bytes: &mut Vec<u8>, count: usize) {
    bytes.extend_from_slice(&(count as u32).to_be_bytes());
}

fn wide_group(kind: &[u8; 4], children: &[Vec<u8>], padding: [u8; 4]) -> Vec<u8> {
    let mut body = kind.to_vec();
    children
        .iter()
        .for_each(|child| body.extend_from_slice(child));
    wide_chunk(b"FOR8", padding, &body)
}
