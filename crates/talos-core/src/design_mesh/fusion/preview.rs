use crate::formats::container::compression::crc32;
use crate::formats::container::zip::Archive;
use crate::formats::input::Budget;

use super::archive::{
    fusion_limits, has_valid_manifest, is_manifest, stop_message, MAX_ARCHIVE_LAYERS,
};

const MAX_PREVIEW_BYTES: usize = 8 << 20;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_PNG_CHUNKS: usize = 4096;
const MAX_PNG_DIM: u32 = 8192;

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
    let (mut previews, mut nested) = (Vec::new(), Vec::new());
    for member in archive.files() {
        let lower = member.name.to_ascii_lowercase();
        let priority = [
            "previews/large.png",
            "previews/big.png",
            "previews/small.png",
        ]
        .iter()
        .position(|name| {
            lower == *name || lower.strip_suffix(name).is_some_and(|p| p.ends_with('/'))
        });
        if let Some(priority) = priority {
            previews.push((priority, member));
        } else if lower.ends_with(".f3d") {
            nested.push(member);
        }
    }
    previews.sort_by_key(|&(priority, member)| (priority, &member.name));
    nested.sort_by_key(|member| &member.name);
    if let Some((_, member)) = previews.first() {
        if member.size > MAX_PREVIEW_BYTES as u64 {
            return Err("Fusion preview PNG exceeds 8 MiB limit".into());
        }
        let data = archive.read(member, budget).map_err(stop_message)?;
        verify_png(&data)?;
        return Ok(Some(data));
    }
    if layer < MAX_ARCHIVE_LAYERS {
        for member in nested {
            let data = archive.read(member, budget).map_err(stop_message)?;
            if let Some(png) = find_preview_in_layer(&data, layer + 1, budget)? {
                return Ok(Some(png));
            }
        }
    }
    Ok(None)
}

fn verify_png(data: &[u8]) -> Result<(), String> {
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
