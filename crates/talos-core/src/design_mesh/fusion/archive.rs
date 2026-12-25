use std::collections::BTreeSet;

use crate::formats::container::zip::{Archive, Member};
use crate::formats::input::{find, Budget, Limits, Stop};

pub(super) const MAX_ARCHIVE_LAYERS: u32 = 2;
const COMPONENT_TAG: &[u8] = b"\x09\0\0\0Component";
const MAX_COMPONENT_IDS: usize = 256;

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
    };
    walk_designs(bytes, &mut budget, |archive, prefix, budget| {
        read_design_blobs(archive, prefix, budget, &mut out)
    })?;
    let unique: BTreeSet<String> = out.component_guids.drain(..).collect();
    out.component_guids = unique.into_iter().take(MAX_COMPONENT_IDS).collect();
    Ok(out)
}

pub(super) fn walk_designs(
    bytes: &[u8],
    budget: &mut Budget,
    mut visit: impl FnMut(&Archive<'_>, &str, &mut Budget) -> Result<(), String>,
) -> Result<(), String> {
    if unpack_layer(bytes, "", 1, budget, &mut visit)? == 0 {
        return Err("archive is not a Fusion .f3d or .f3z design".into());
    }
    Ok(())
}

fn unpack_layer(
    bytes: &[u8],
    prefix: &str,
    layer: u32,
    budget: &mut Budget,
    visit: &mut impl FnMut(&Archive<'_>, &str, &mut Budget) -> Result<(), String>,
) -> Result<usize, String> {
    let archive = Archive::open(bytes, budget).map_err(stop_message)?;
    let is_f3d = is_design_archive(&archive, budget);
    let nested_f3ds: Vec<Member> = archive
        .files()
        .filter(|m| m.name.to_ascii_lowercase().ends_with(".f3d"))
        .cloned()
        .collect();
    let mut designs = usize::from(is_f3d);
    if is_f3d {
        visit(&archive, prefix, budget)?;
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
            designs += unpack_layer(&data, &next_prefix, layer + 1, budget, visit)?;
        }
    }
    Ok(designs)
}

const ASSET_UTF16: &[u8] = b"F\0u\0s\0i\0o\0n\0A\0s\0s\0e\0t\0N\0a\0m\0e\0";

pub(super) fn is_manifest(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "manifest.dat" || lower.ends_with("/manifest.dat")
}

pub(super) fn has_valid_manifest(archive: &Archive, budget: &mut Budget) -> bool {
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

pub(super) fn classify_blob(lower: &str) -> Option<BlobKind> {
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

pub(super) fn stop_message(stop: Stop) -> String {
    match stop {
        Stop::Limit(m) | Stop::Invalid(m) | Stop::Unsupported(m) => m,
    }
}
