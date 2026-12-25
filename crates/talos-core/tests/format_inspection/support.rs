use serde_json::Value;
use talos_core::formats::{
    inspect_bytes, Confidence, EntryKind, InspectionReport, Limits, SnapshotFiles, Source, Status,
    WarningCode,
};

pub fn inspect(path: &str, bytes: &[u8]) -> InspectionReport {
    inspect_with(path, bytes, &Limits::default())
}

pub fn inspect_with(path: &str, bytes: &[u8], limits: &Limits) -> InspectionReport {
    let files = None;
    inspect_bytes(Source { path, bytes, files }, limits)
}

pub fn inspect_among(path: &str, bytes: &[u8], tracked: &[&str]) -> InspectionReport {
    let entries = tracked.iter().map(|path| {
        let link = path.strip_prefix("link:");
        let kind = link.map_or(EntryKind::File, |_| EntryKind::Link);
        (link.unwrap_or(path).to_string(), kind)
    });
    let files = SnapshotFiles::new(entries);
    let files = Some(&files);
    inspect_bytes(Source { path, bytes, files }, &Limits::default())
}

pub fn json(report: &InspectionReport) -> Value {
    serde_json::to_value(report).unwrap()
}

pub fn warns(report: &InspectionReport, code: WarningCode) -> bool {
    report.warnings.iter().any(|warning| warning.code == code)
}

#[track_caller]
pub fn assert_unknown(path: &str, bytes: &[u8]) {
    let report = inspect(path, bytes);
    assert_eq!(report.confidence, Confidence::Unknown, "{path} {report:?}");
    assert_eq!(report.status, Status::Unavailable);
    assert_eq!(report.format_id, None);
    assert!(report.candidates.is_empty());
}

pub fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg())
        })
    })
}

pub fn stored_deflate(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    let blocks = bytes.chunks(65_535).count().max(1);
    for index in 0..blocks {
        let start = index * 65_535;
        let block = &bytes[start..bytes.len().min(start + 65_535)];
        let size = block.len() as u16;
        output.push(u8::from(index + 1 == blocks));
        output.extend(size.to_le_bytes());
        output.extend((!size).to_le_bytes());
        output.extend(block);
    }
    output
}

pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut output = b"\x1f\x8b\x08\0\0\0\0\0\0\xff".to_vec();
    output.extend(stored_deflate(bytes));
    output.extend(crc32(bytes).to_le_bytes());
    output.extend((bytes.len() as u32).to_le_bytes());
    output
}

pub struct ZipEntry<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub declared: Option<u32>,
    pub flags: u16,
}

pub fn entry<'a>(name: &'a str, data: &'a [u8]) -> ZipEntry<'a> {
    ZipEntry {
        name,
        data,
        declared: None,
        flags: 0,
    }
}

pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, data)| entry(name, data))
        .collect();
    zip_entries(&entries)
}

pub fn zip_entries(entries: &[ZipEntry]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut directory = Vec::new();
    for item in entries {
        let packed = stored_deflate(item.data);
        let mut common = Vec::new();
        common.extend(20u16.to_le_bytes());
        common.extend(item.flags.to_le_bytes());
        common.extend(8u16.to_le_bytes());
        common.extend([0; 4]);
        common.extend(crc32(item.data).to_le_bytes());
        common.extend((packed.len() as u32).to_le_bytes());
        common.extend(
            item.declared
                .unwrap_or(item.data.len() as u32)
                .to_le_bytes(),
        );
        common.extend((item.name.len() as u16).to_le_bytes());
        common.extend([0; 2]);
        directory.extend(b"PK\x01\x02\x14\0");
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend((output.len() as u32).to_le_bytes());
        directory.extend(item.name.as_bytes());
        output.extend(b"PK\x03\x04");
        output.extend(common);
        output.extend(item.name.as_bytes());
        output.extend(packed);
    }
    let start = output.len() as u32;
    let count = (entries.len() as u16).to_le_bytes();
    output.extend(&directory);
    output.extend(b"PK\x05\x06\0\0\0\0");
    output.extend(count);
    output.extend(count);
    output.extend((directory.len() as u32).to_le_bytes());
    output.extend(start.to_le_bytes());
    output.extend([0; 2]);
    output
}
