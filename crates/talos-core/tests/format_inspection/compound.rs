use talos_core::formats::{Confidence, Metadata, Status, WarningCode};

use super::support::{assert_unknown, crc32, inspect, json, stored_deflate, warns};

const FREE: u32 = u32::MAX;
const END: u32 = 0xffff_fffe;

struct Entry {
    name: &'static str,
    kind: u8,
    next: u32,
    child: u32,
    data: &'static [u8],
}

fn entry(name: &'static str, kind: u8, next: u32, child: u32, data: &'static [u8]) -> Entry {
    Entry {
        name,
        kind,
        next,
        child,
        data,
    }
}

fn words(values: &[u32], count: usize) -> Vec<u8> {
    let filled = values.iter().copied().chain(std::iter::repeat(FREE));
    filled.take(count).flat_map(u32::to_le_bytes).collect()
}

fn compound(entries: &[Entry]) -> Vec<u8> {
    let mut mini = Vec::new();
    let mut mini_fat = Vec::new();
    let mut directory = Vec::new();
    for item in entries {
        let start = if item.data.is_empty() {
            END
        } else {
            let start = mini_fat.len() as u32;
            let sectors = item.data.len().div_ceil(64) as u32;
            mini_fat.extend((1..sectors).map(|at| start + at).chain([END]));
            mini.extend(item.data);
            mini.resize(mini_fat.len() * 64, 0);
            start
        };
        let mut record: Vec<u8> = item
            .name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let length = record.len() as u16 + 2;
        record.resize(64, 0);
        record.extend(length.to_le_bytes());
        record.extend([item.kind, 1]);
        record.extend(words(&[FREE, item.next, item.child], 3));
        record.extend([0; 36]);
        record.extend(start.to_le_bytes());
        record.extend((item.data.len() as u64).to_le_bytes());
        directory.extend(record);
    }
    let sectors = directory.len().div_ceil(512) as u32;
    let stream = 2 + sectors;
    directory[116..120].copy_from_slice(&stream.to_le_bytes());
    directory[120..124].copy_from_slice(&(mini.len() as u32).to_le_bytes());
    directory.resize(sectors as usize * 512, 0);
    mini.resize(mini.len().next_multiple_of(512).max(512), 0);
    let mut fat = vec![0xffff_fffd, END];
    let mut run = |count: u32| {
        let start = fat.len() as u32;
        fat.extend((1..count).map(|at| start + at).chain([END]));
    };
    run(sectors);
    run(mini.len() as u32 / 512);
    let mut bytes = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    bytes.extend([0; 16]);
    for value in [0x3eu16, 3, 0xfffe, 9, 6] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([0; 6]);
    for value in [0, 1, 2, 0, 4_096, 1, 1, END, 0] {
        bytes.extend(u32::to_le_bytes(value));
    }
    bytes.extend(words(&[0], 109));
    bytes.extend(words(&fat, 128));
    bytes.extend(words(&mini_fat, 128));
    bytes.extend(directory);
    bytes.extend(mini);
    bytes
}

const PROPERTIES: &[u8] = b"<Properties><property name=\"Material\"><vt:lpwstr>6061 &amp; T6\
    </vt:lpwstr></property></Properties>";

fn document() -> Vec<Entry> {
    vec![
        entry("Root Entry", 5, FREE, 1, b""),
        entry("Contents", 1, 3, 2, b""),
        entry("Config-0", 2, FREE, FREE, b"configuration"),
        entry("_MO_VERSION_13000", 1, 5, 4, b""),
        entry("History", 2, FREE, FREE, b"history"),
        entry("docProps", 1, FREE, 6, b""),
        entry("custom.xml", 2, FREE, FREE, PROPERTIES),
    ]
}

#[test]
fn compound_solidworks_reports_versions_and_properties() {
    for (name, id, role) in [
        ("Plate.SLDPRT", "native/solidworks-part", "part"),
        ("car.sldasm", "native/solidworks-assembly", "assembly"),
        ("sheet.slddrw", "native/solidworks-drawing", "drawing"),
    ] {
        let report = inspect(name, &compound(&document()));
        assert_eq!(report.format_id, Some(id), "{report:?}");
        assert_eq!(report.confidence, Confidence::Candidate);
        assert_eq!(report.status, Status::Partial);
        assert_eq!(report.format_version.as_deref(), Some("13000"));
        assert!(warns(&report, WarningCode::ProviderMissing));
        let Metadata::SolidWorks(found) = &report.metadata else {
            panic!("{:?}", report.metadata);
        };
        assert_eq!((found.container, found.role), ("compound_file", role));
        assert_eq!(found.configuration_streams, 1);
        assert_eq!(found.custom_properties["Material"], "6061 & T6");
    }
}

#[test]
fn other_compound_files_are_not_solidworks() {
    let workbook = [
        entry("Root Entry", 5, FREE, 1, b""),
        entry("Workbook", 2, FREE, FREE, b"spreadsheet"),
    ];
    assert_unknown("plate.sldprt", &compound(&workbook));
    assert_unknown("plate.doc", &compound(&document()));
    assert_unknown("plate.sldprt", b"\0\x01\xff opaque payload");
}

#[test]
fn compound_directories_reject_cycles_and_survive_damage() {
    let mut looped = document();
    looped[5].next = 1;
    let report = inspect("plate.sldprt", &compound(&looped));
    assert_eq!(report.format_id, None);
    assert!(warns(&report, WarningCode::InvalidRecord));
    let bytes = compound(&document());
    for at in 0..bytes.len() {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0x5a;
        inspect("plate.sldprt", &damaged);
        if at % 11 == 0 {
            inspect("plate.sldprt", &bytes[..at]);
        }
    }
}

fn block(name: &str, data: &[u8], turn: u32) -> Vec<u8> {
    let packed = stored_deflate(data);
    let mut bytes = b"\x9a\x01\x02\x03\x14\x00\x06\x00\x08\x00\0\0\0\0".to_vec();
    bytes.extend(crc32(data).to_le_bytes());
    bytes.extend((packed.len() as u32).to_le_bytes());
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend((name.len() as u32).to_le_bytes());
    bytes.extend(name.bytes().map(|byte| byte.rotate_right(turn)));
    bytes.extend(packed);
    bytes
}

fn blocks(turn: u32) -> Vec<u8> {
    let mut bytes = vec![0x47; 8];
    bytes.extend(block("_MO_VERSION_15000/History", b"history", turn));
    bytes.extend(block("Contents/Config-0", b"configuration", turn));
    bytes.extend(block("PreviewPNG", b"png", turn));
    bytes.extend(block("docProps/custom.xml", PROPERTIES, turn));
    bytes
}

#[test]
fn block_containers_need_a_verified_document_stream() {
    for turn in 0..8 {
        let report = json(&inspect("plate.sldprt", &blocks(turn)));
        assert_eq!(report["format_version"], "15000", "{turn} {report}");
        assert_eq!(report["confidence"], "candidate");
        assert_eq!(report["metadata"]["container"], "block_container");
        assert_eq!(report["metadata"]["has_preview"], true);
        assert_eq!(
            report["metadata"]["custom_properties"]["Material"],
            "6061 & T6"
        );
    }
    let mut damaged = blocks(4);
    let data = damaged
        .windows(7)
        .position(|part| part == b"history")
        .unwrap();
    damaged[data] ^= 1;
    assert_unknown("plate.sldprt", &damaged);
    assert_unknown("plate.sldprt", &block("notes.txt", b"history", 0));
}
