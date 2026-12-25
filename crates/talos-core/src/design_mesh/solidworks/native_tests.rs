use std::io::Read;

use flate2::read::ZlibDecoder;
use serde_json::Value;

use super::tests::{build_blocks, build_cfb};
use super::{assembly_references, preview_png, scene};

const BODY: &[u8] = b"\xff\xff\x01\0\x14\0uoTempBodyTessData_c";
const FACE: &[u8] = b"\xff\xff\x01\0\x14\0uoTempFaceTessData_c";
const ASSEMBLY: &[u8] = b"\xff\xff\x01\0\x17\0uoTempAssemblySHDData_c";
const PART: &[u8] = b"\xff\xff\x01\0\x14\0uoTempPartTessData_c";

fn words(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn numbers(out: &mut Vec<u8>, values: &[f64]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn word(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn text(out: &mut Vec<u8>, value: &str) {
    out.extend([255, 254, 255, value.encode_utf16().count() as u8]);
    out.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
}

fn face(out: &mut Vec<u8>) {
    words(out, &[3, 2, 4, 8, 2, 2, 4, 3, 12, 100, 2, 7]);
    for point in [
        [0.0f32, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 3.0, 0.0],
        [2.0, 3.0, 0.0],
        [0.0, 0.0, 1.0],
        [2.0, 0.0, 1.0],
        [0.0, 3.0, 1.0],
    ] {
        out.extend(point.into_iter().flat_map(f32::to_le_bytes));
    }
    words(out, &[12, 100, 2, 7]);
    for _ in 0..7 {
        words(out, &[0, 0, 1.0_f32.to_bits()]);
    }
    words(out, &[4, 8, 2, 10]);
    words(out, &[0; 10]);
    words(out, &[4, 8, 2, 2, 6, 4, 1, 8, 2, 10]);
    out.extend([0; 10]);
}

fn header() -> Vec<u8> {
    let mut data = Vec::new();
    words(&mut data, &[1, 1]);
    data
}

fn body(out: &mut Vec<u8>) {
    out.extend_from_slice(BODY);
    word(out, 1);
    out.extend_from_slice(FACE);
    face(out);
}

fn file(display: &[u8]) -> Vec<u8> {
    build_blocks(
        &[
            ("Contents/CMgr", b"cache descriptor"),
            ("Contents/DisplayLists", display),
            ("Header2", b"h"),
        ],
        4,
    )
}

#[test]
fn native_part_strips_and_later_document_proof() {
    let mut data = header();
    word(&mut data, 1);
    body(&mut data);
    let result = scene(&file(&data)).unwrap();
    assert_eq!(
        result["geometry"]["indices"],
        serde_json::json!([0, 1, 2, 2, 1, 3, 4, 5, 6])
    );
    assert_eq!(result["objects"][0]["triangle_count"], 3);

    let legacy_buffer = [
        3,
        0,
        0,
        0,
        1.0_f32.to_bits(),
        0,
        0,
        0,
        1.0_f32.to_bits(),
        0,
        3,
        0,
        1,
        2,
    ];
    data[10 + BODY.len()..12 + BODY.len()].copy_from_slice(&2u16.to_le_bytes());
    while data.len() % 4 != 0 {
        data.push(0);
    }
    words(&mut data, &legacy_buffer);
    assert!(scene(&file(&data))
        .unwrap_err()
        .starts_with("no_3d_geometry"));
}

#[test]
fn native_body_references_preserve_separate_ranges() {
    let mut data = header();
    word(&mut data, 2);
    body(&mut data);
    data.extend_from_slice(b"trailing face fields");
    word(&mut data, 0x8029);
    word(&mut data, 1);
    word(&mut data, 0x802b);
    face(&mut data);
    let result = scene(&file(&data)).unwrap();
    let objects = result["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0]["triangle_count"], 3);
    assert_eq!(objects[1]["first_triangle"], 3);
    assert_eq!(objects[1]["triangle_count"], 3);
}

fn occurrence(out: &mut Vec<u8>, name: &str, mirrored: bool) {
    text(out, name);
    out.push(u8::from(mirrored));
    if mirrored {
        numbers(out, &[0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0]);
    }
    numbers(out, &[if mirrored { 5.0 } else { 0.0 }, 2.0, 0.0, 1.0]);
    out.push(0);
    out.extend([0; 82]);
    text(out, "Default");
    out.extend([0; 12]);
    text(out, "Link");
    text(out, "C:\\assets\\Link.SLDPRT");
    out.extend([0; 44]);
    words(out, &[u32::MAX, 0]);
}

#[test]
fn native_assembly_applies_saved_transforms_and_reuses_embedded_part() {
    let mut data = header();
    word(&mut data, 2);
    data.extend_from_slice(ASSEMBLY);
    occurrence(&mut data, "Link-1@Test", false);
    data.extend_from_slice(PART);
    word(&mut data, 1);
    body(&mut data);
    word(&mut data, 0x8025);
    occurrence(&mut data, "Link-2@Test", true);
    word(&mut data, 0x004a);
    let result = scene(&file(&data)).unwrap();
    let objects = result["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[1]["name"], "Link-2@Test");
    assert_eq!(objects[1]["properties"]["mirrored_transform"], true);
    let positions = result["geometry"]["positions"].as_array().unwrap();
    assert_eq!(
        &positions[21..30],
        &serde_json::json!([5., 2., 0., 5., 4., 0., 2., 2., 0.])
            .as_array()
            .unwrap()[..]
    );
    let indices = result["geometry"]["indices"].as_array().unwrap();
    assert_eq!(
        &indices[9..12],
        &[Value::from(7), Value::from(9), Value::from(8)]
    );
}

#[test]
fn empty_contents_streams_are_safe_during_reference_lookup() {
    let file = build_blocks(
        &[
            ("Header2", b"Model.SLDPRT"),
            ("Contents/View Orientation Data", b""),
        ],
        4,
    );
    assert_eq!(assembly_references(&file).unwrap(), ["Model.SLDPRT"]);
}

fn rle_preview(commands: &[u8]) -> Vec<u8> {
    let mut dib = Vec::new();
    words(&mut dib, &[(40 + 8 + commands.len()) as u32, 40, 3, 2]);
    word(&mut dib, 1);
    word(&mut dib, 8);
    words(&mut dib, &[1, commands.len() as u32, 0, 0, 2, 0]);
    dib.extend([0, 0, 0, 0, 0, 0, 255, 0]);
    dib.extend_from_slice(commands);
    dib
}

#[test]
fn drawing_previews_decode_bounded_length_prefixed_rle8() {
    let dib = rle_preview(&[3, 1, 0, 0, 0, 3, 0, 1, 0, 0, 0, 1]);
    let mut display = super::native_display::DRAWING_HEADER.to_vec();
    word(&mut display, 1);
    body(&mut display);
    let streams: &[(&str, &[u8])] = &[
        ("Header2", b"h"),
        ("DWG/DWG_HEADER", b"drawing"),
        ("Contents/DisplayLists", &display),
        ("Preview", &dib),
    ];
    let file = build_blocks(streams, 4);
    assert!(scene(&file).unwrap_err().starts_with("no_3d_geometry"));

    let mut shaded = header();
    word(&mut shaded, 1);
    body(&mut shaded);
    let mut with_shaded = streams.to_vec();
    with_shaded.push(("Contents/Config-0-DisplayLists", &shaded));
    let result = scene(&build_blocks(&with_shaded, 4)).unwrap();
    assert_eq!(result["objects"][0]["triangle_count"], 3);
    let png = preview_png(&file).unwrap();
    let size = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
    assert_eq!(&png[37..41], b"IDAT");
    let mut decoded = Vec::new();
    ZlibDecoder::new(&png[41..41 + size])
        .read_to_end(&mut decoded)
        .unwrap();
    assert_eq!(
        decoded,
        [0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0]
    );
    for malformed in [
        &[4, 1, 0, 1][..],
        &[3, 2, 0, 1],
        &[0, 2, 0, 2, 0, 1],
        &[3, 1, 0],
    ] {
        let dib = rle_preview(malformed);
        assert!(preview_png(&build_cfb(&[("Header2", b"h"), ("Preview", &dib)])).is_err());
    }
}

#[test]
fn minimum_uncompressed_dib_can_also_be_length_prefixed() {
    let mut dib = Vec::new();
    words(&mut dib, &[40, 1, 1]);
    word(&mut dib, 1);
    word(&mut dib, 24);
    words(&mut dib, &[0, 4, 0, 0, 0, 0]);
    dib.extend([20, 40, 60, 0]);
    let png = preview_png(&build_cfb(&[("Header2", b"h"), ("Preview", &dib)])).unwrap();
    let mut prefixed = Vec::new();
    words(&mut prefixed, &[dib.len() as u32]);
    prefixed.extend(dib);
    assert_eq!(
        preview_png(&build_cfb(&[("Header2", b"h"), ("Preview", &prefixed)])).unwrap(),
        png
    );
}

#[test]
fn an_invalid_block_cannot_hide_verified_display_and_preview_streams() {
    let mut display = header();
    word(&mut display, 1);
    body(&mut display);
    let dib = rle_preview(&[3, 1, 0, 0, 3, 0, 0, 1]);
    let embedded = build_blocks(
        &[
            ("Contents/DisplayLists", &display),
            ("Preview", &dib),
            ("Header2", b"h"),
        ],
        4,
    );
    let mut file = b"\0\0\0\0\x14\0\x06\0\x08\0\0\0\0\0".to_vec();
    let name = "PreviewPNG";
    words(
        &mut file,
        &[0, (1 + embedded.len()) as u32, 1, name.len() as u32],
    );
    file.extend(name.bytes().map(|b| b.rotate_right(4)));
    file.push(7);
    file.extend(embedded);
    assert_eq!(scene(&file).unwrap()["objects"][0]["triangle_count"], 3);
    assert!(preview_png(&file)
        .unwrap()
        .starts_with(b"\x89PNG\r\n\x1a\n"));
}
