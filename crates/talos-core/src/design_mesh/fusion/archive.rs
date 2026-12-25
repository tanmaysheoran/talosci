use std::collections::BTreeSet;

use crate::formats::container::compression::crc32;
use crate::formats::container::zip::{Archive, Member};
use crate::formats::input::{find, Budget, Limits, Stop};

pub(super) const MAX_PREVIEW_BYTES: usize = 8 << 20;
const MAX_ARCHIVE_LAYERS: u32 = 2;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const COMPONENT_TAG: &[u8] = b"\x09\0\0\0Component";
const MAX_COMPONENT_IDS: usize = 256;
const MAX_PNG_CHUNKS: usize = 4096;
const MAX_PNG_DIM: u32 = 8192;

pub(super) struct Blob {
    pub(super) design: String,
    pub(super) path: String,
    pub(super) data: Vec<u8>,
    pub(super) kind: BlobKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BlobKind {
    Sab,
    SabHistory,
    Tsm,
    Stl,
    Obj,
}

pub(super) struct ExtractedArchive {
    pub(super) blobs: Vec<Blob>,
    pub(super) component_guids: Vec<String>,
    pub(super) design_count: usize,
}

pub(super) fn fusion_limits() -> Limits {
    Limits {
        input_bytes: 32 << 20,
        expanded_bytes: 64 << 20,
        member_bytes: 32 << 20,
        archive_entries: 4096,
        archive_layers: MAX_ARCHIVE_LAYERS,
        ..Limits::default()
    }
}

pub(super) fn extract_archive(bytes: &[u8]) -> Result<ExtractedArchive, String> {
    let limits = fusion_limits();
    let mut budget = Budget::new(&limits);
    let mut out = ExtractedArchive {
        blobs: Vec::new(),
        component_guids: Vec::new(),
        design_count: 0,
    };
    unpack_layer(bytes, "", 1, &mut budget, &mut out)?;
    if out.design_count == 0 {
        return Err("archive is not a Fusion .f3d or .f3z design".into());
    }
    let unique: BTreeSet<String> = out.component_guids.drain(..).collect();
    out.component_guids = unique.into_iter().take(MAX_COMPONENT_IDS).collect();
    Ok(out)
}

fn unpack_layer(
    bytes: &[u8],
    prefix: &str,
    layer: u32,
    budget: &mut Budget,
    out: &mut ExtractedArchive,
) -> Result<(), String> {
    let archive = Archive::open(bytes, budget).map_err(stop_message)?;
    let is_f3d = is_design_archive(&archive, budget);
    let nested_f3ds: Vec<Member> = archive
        .files()
        .filter(|m| m.name.to_ascii_lowercase().ends_with(".f3d"))
        .cloned()
        .collect();
    if is_f3d {
        out.design_count += 1;
        read_design_blobs(&archive, prefix, budget, out)?;
    }
    if !nested_f3ds.is_empty() {
        if layer >= MAX_ARCHIVE_LAYERS {
            return Err("packaged Fusion designs exceed archive layer limit".into());
        }
        for member in nested_f3ds {
            let data = archive.read(&member, budget).map_err(stop_message)?;
            let next_prefix = if prefix.is_empty() {
                member.name
            } else {
                format!("{prefix}/{}", member.name)
            };
            unpack_layer(&data, &next_prefix, layer + 1, budget, out)?;
        }
    }
    Ok(())
}

const ASSET_UTF16: &[u8] = b"F\0u\0s\0i\0o\0n\0A\0s\0s\0e\0t\0N\0a\0m\0e\0";

fn is_manifest(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "manifest.dat" || lower.ends_with("/manifest.dat")
}

fn has_valid_manifest(archive: &Archive, budget: &mut Budget) -> bool {
    archive
        .files()
        .find(|m| is_manifest(&m.name))
        .is_some_and(|m| {
            archive.read(m, budget).is_ok_and(|b| {
                find(&b, b"FusionDocType").is_some() || find(&b, ASSET_UTF16).is_some()
            })
        })
}

fn is_design_archive(archive: &Archive, budget: &mut Budget) -> bool {
    has_valid_manifest(archive, budget)
        && (archive
            .files()
            .any(|m| m.name.to_ascii_lowercase().contains(".blobparts/"))
            || has_design_streams(archive))
}

fn has_design_streams(archive: &Archive) -> bool {
    let folders = |file: &str| -> BTreeSet<String> {
        archive
            .files()
            .filter_map(|m| {
                m.name
                    .to_ascii_lowercase()
                    .strip_suffix(file)?
                    .strip_suffix('/')
                    .map(str::to_owned)
            })
            .collect()
    };
    folders("bulkstream.dat")
        .intersection(&folders("metastream.dat"))
        .next()
        .is_some()
}

fn read_design_blobs(
    archive: &Archive,
    prefix: &str,
    budget: &mut Budget,
    out: &mut ExtractedArchive,
) -> Result<(), String> {
    let mut members: Vec<Member> = archive.files().cloned().collect();
    members.sort_by(|a, b| a.name.cmp(&b.name));
    for member in members {
        let lower = member.name.to_ascii_lowercase();
        if lower == "metastream.dat" || lower.ends_with("/metastream.dat") {
            let meta = archive.read(&member, budget).map_err(stop_message)?;
            for guid in extract_component_guids(&meta) {
                if out.component_guids.len() < MAX_COMPONENT_IDS * 4 {
                    out.component_guids.push(guid);
                }
            }
            continue;
        }
        if let Some(kind) = classify_blob(&lower) {
            let data = archive.read(&member, budget).map_err(stop_message)?;
            out.blobs.push(Blob {
                design: prefix.to_owned(),
                path: member.name,
                data,
                kind,
            });
        }
    }
    Ok(())
}

fn classify_blob(lower: &str) -> Option<BlobKind> {
    let is_mesh = (lower.contains("mesh") && lower.contains(".blobparts/"))
        || lower.contains("graphics.blobparts/")
        || lower.contains("tessellation.blobparts/");
    if lower.contains(".blobparts/") && lower.ends_with(".smb") {
        Some(BlobKind::Sab)
    } else if lower.contains(".blobparts/") && lower.ends_with(".smbh") {
        Some(BlobKind::SabHistory)
    } else if lower.ends_with(".tsm") {
        Some(BlobKind::Tsm)
    } else if is_mesh && lower.ends_with(".stl") {
        Some(BlobKind::Stl)
    } else if is_mesh && lower.ends_with(".obj") {
        Some(BlobKind::Obj)
    } else {
        None
    }
}

pub(super) fn extract_component_guids(meta: &[u8]) -> Vec<String> {
    let mut ids = BTreeSet::new();
    let mut pos = 0usize;
    while let Some(rel) = find(&meta[pos..], COMPONENT_TAG) {
        let start = pos + rel + COMPONENT_TAG.len();
        pos = start;
        let tail = &meta[start..meta.len().min(start + 64)];
        let offset = if tail.starts_with(&[0, 0, 0, 0]) {
            4
        } else if tail.starts_with(&[1, 0, 0, 0]) {
            12
        } else {
            continue;
        };
        if tail.len() >= offset + 40 && &tail[offset..offset + 4] == b"$\0\0\0" {
            let raw = &tail[offset + 4..offset + 40];
            if is_guid(raw) {
                if let Ok(text) = std::str::from_utf8(raw) {
                    ids.insert(text.to_ascii_lowercase());
                }
            }
        }
        if ids.len() >= MAX_COMPONENT_IDS {
            break;
        }
    }
    ids.into_iter().collect()
}

fn is_guid(raw: &[u8]) -> bool {
    raw.len() == 36
        && raw.iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

pub(super) fn extract_preview_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let limits = fusion_limits();
    let mut budget = Budget::new(&limits);
    find_preview_in_layer(bytes, 1, &mut budget)?
        .ok_or_else(|| "no valid preview PNG found in Fusion archive".into())
}

fn find_preview_in_layer(
    bytes: &[u8],
    layer: u32,
    budget: &mut Budget,
) -> Result<Option<Vec<u8>>, String> {
    let archive = Archive::open(bytes, budget).map_err(stop_message)?;
    if archive.files().any(|m| is_manifest(&m.name)) && !has_valid_manifest(&archive, budget) {
        return Err("archive is not a Fusion .f3d or .f3z design".into());
    }
    let (mut large, mut small, mut nested) = (Vec::new(), Vec::new(), Vec::new());
    for member in archive.files() {
        let lower = member.name.to_ascii_lowercase();
        if lower == "previews/large.png" || lower.ends_with("/previews/large.png") {
            large.push(member.clone());
        } else if lower == "previews/small.png" || lower.ends_with("/previews/small.png") {
            small.push(member.clone());
        } else if lower.ends_with(".f3d") {
            nested.push(member.clone());
        }
    }
    large.sort_by(|a, b| a.name.cmp(&b.name));
    small.sort_by(|a, b| a.name.cmp(&b.name));
    nested.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(member) = large.into_iter().chain(small).next() {
        if member.size > MAX_PREVIEW_BYTES as u64 {
            return Err("Fusion preview PNG exceeds 8 MiB limit".into());
        }
        let data = archive.read(&member, budget).map_err(stop_message)?;
        verify_png(&data)?;
        return Ok(Some(data));
    }
    if layer < MAX_ARCHIVE_LAYERS {
        for member in nested {
            let data = archive.read(&member, budget).map_err(stop_message)?;
            if let Some(png) = find_preview_in_layer(&data, layer + 1, budget)? {
                return Ok(Some(png));
            }
        }
    }
    Ok(None)
}

pub(super) fn verify_png(data: &[u8]) -> Result<(), String> {
    if data.is_empty() || data.len() > MAX_PREVIEW_BYTES || !data.starts_with(PNG_SIGNATURE) {
        return Err("Fusion preview does not have a valid bounded PNG signature".into());
    }
    let mut offset = PNG_SIGNATURE.len();
    let (mut chunks, mut saw_ihdr, mut saw_idat) = (0usize, false, false);
    while offset < data.len() {
        let hdr_end = offset
            .checked_add(8)
            .filter(|&e| e <= data.len())
            .ok_or("truncated PNG chunk header")?;
        let length = be_u32(&data[offset..offset + 4]) as usize;
        let kind = &data[offset + 4..hdr_end];
        let payload_end = hdr_end
            .checked_add(length)
            .ok_or("PNG chunk length overflow")?;
        let chunk_end = payload_end
            .checked_add(4)
            .filter(|&e| e <= data.len())
            .ok_or("truncated PNG chunk payload")?;
        chunks += 1;
        if chunks > MAX_PNG_CHUNKS || !kind.iter().all(u8::is_ascii_alphabetic) {
            return Err("invalid PNG chunk table".into());
        }
        if crc32(&data[offset + 4..payload_end]) != be_u32(&data[payload_end..chunk_end]) {
            return Err("PNG chunk CRC mismatch".into());
        }
        let payload = &data[hdr_end..payload_end];
        if chunks == 1 {
            if kind != b"IHDR" || length != 13 {
                return Err("PNG missing valid IHDR chunk".into());
            }
            validate_ihdr(payload)?;
            saw_ihdr = true;
        } else if kind == b"IDAT" {
            saw_idat = true;
        } else if kind == b"IEND" {
            if length != 0 || chunk_end != data.len() || !saw_ihdr || !saw_idat {
                return Err("PNG IEND chunk is invalid".into());
            }
            return Ok(());
        }
        offset = chunk_end;
    }
    Err("PNG missing IEND chunk".into())
}

fn validate_ihdr(p: &[u8]) -> Result<(), String> {
    let (w, h) = (be_u32(&p[0..4]), be_u32(&p[4..8]));
    let ok = (1..=MAX_PNG_DIM).contains(&w)
        && (1..=MAX_PNG_DIM).contains(&h)
        && matches!(p[8], 1 | 2 | 4 | 8 | 16)
        && matches!(p[9], 0 | 2 | 3 | 4 | 6)
        && p[10] == 0
        && p[11] == 0
        && p[12] <= 1;
    ok.then_some(())
        .ok_or_else(|| "unsupported or invalid PNG IHDR parameters".into())
}

fn be_u32(s: &[u8]) -> u32 {
    u32::from_be_bytes([s[0], s[1], s[2], s[3]])
}

fn stop_message(stop: Stop) -> String {
    match stop {
        Stop::Limit(m) | Stop::Invalid(m) | Stop::Unsupported(m) => m,
    }
}
