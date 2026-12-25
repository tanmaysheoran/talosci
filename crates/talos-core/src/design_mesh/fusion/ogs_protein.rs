use std::collections::BTreeMap;

use crate::formats::container::zip::Archive;
use crate::formats::input::{find, Budget, Bytes, Limits};

const MAX_BLOB_BYTES: u64 = 512 * 1024;
const MAX_INSTANCE_BYTES: u64 = 256 * 1024;
const MAX_BLOBS: usize = 16;
const INSTANCE_HEADER: &[u8] = b"\x80\0\x01\0";
pub(super) type Rgb = [f64; 3];
pub(super) type Palette = BTreeMap<String, Option<Rgb>>;

pub(super) fn read(archive: &Archive<'_>) -> BTreeMap<String, Palette> {
    let limits = Limits {
        expanded_bytes: 2 << 20,
        member_bytes: MAX_BLOB_BYTES,
        archive_entries: 128,
        ..Limits::default()
    };
    let mut budget = Budget::new(&limits);
    let mut assets = BTreeMap::<String, Palette>::new();
    for (prefix, member) in archive
        .files()
        .filter_map(|member| {
            let lower = member.name.to_ascii_lowercase();
            let (prefix, blob) = lower.rsplit_once("proteinassets.blobparts/")?;
            if (!prefix.is_empty() && !prefix.ends_with('/'))
                || !blob.starts_with("proteinasset.")
                || !blob.ends_with(".protein")
                || blob.contains('/')
                || member.size > MAX_BLOB_BYTES
            {
                return None;
            }
            Some((prefix.trim_end_matches('/').to_owned(), member))
        })
        .take(MAX_BLOBS)
    {
        let Some(bytes) = archive.read(member, &mut budget).ok() else {
            continue;
        };
        let Some(records) = instances(&bytes, &mut budget) else {
            continue;
        };
        let palette = assets.entry(prefix).or_default();
        for (id, rgb) in parse_instances(&records) {
            merge(palette, id, rgb);
        }
    }
    assets
}

fn instances(bytes: &[u8], budget: &mut Budget<'_>) -> Option<Vec<u8>> {
    let archive = Archive::open(bytes, budget).ok()?;
    let mut files = archive.files().filter(|member| {
        member.name == "AssetData/InstanceProperties.bin"
            || member.name.ends_with("/AssetData/InstanceProperties.bin")
    });
    let member = files.next()?;
    if files.next().is_some() || member.size > MAX_INSTANCE_BYTES {
        return None;
    }
    archive.read(member, budget).ok()
}

fn parse_instances(mut bytes: &[u8]) -> Palette {
    let mut generic = Palette::new();
    let mut opaque = Palette::new();
    while let Some(offset) = find(bytes, INSTANCE_HEADER) {
        bytes = &bytes[offset + INSTANCE_HEADER.len()..];
        let mut input = Bytes::little(bytes);
        let Some(schema) = string(&mut input) else {
            continue;
        };
        let (slot, prefix, suffix, palette) = match schema {
            b"GenericSchema" => (
                120,
                &b"\0\0\0\0\xf0\x3f\0"[..],
                &b"\0\x02\0\0"[..],
                &mut generic,
            ),
            b"PrismOpaqueSchema" => (
                16,
                &b"\x80\0\0\0\0\0\0"[..],
                &b"\0\x01\0\0"[..],
                &mut opaque,
            ),
            _ => continue,
        };
        let Some(id) =
            string(&mut input).and_then(|id| guid(id.strip_suffix(b"_Post2015").unwrap_or(id)))
        else {
            continue;
        };
        if string(&mut input).is_none() || string(&mut input).and_then(guid).is_none() {
            continue;
        }
        let position = input.position() + slot;
        let mut property = Bytes::little(bytes).at(position - prefix.len());
        if property.take(prefix.len()).ok() != Some(prefix) {
            continue;
        }
        let color = (|| {
            let [r, g, b, alpha] = [(); 4].map(|()| property.u64().map(f64::from_bits));
            let [r, g, b, alpha] = [r.ok()?, g.ok()?, b.ok()?, alpha.ok()?];
            if [r, g, b, alpha].iter().all(|v| (0.0..=1.0).contains(v))
                && property.take(suffix.len()).ok() == Some(suffix)
            {
                Some([r, g, b])
            } else {
                None
            }
        })();
        merge(palette, id, color);
    }
    for (id, color) in opaque {
        generic.entry(id).or_insert(color);
    }
    generic
}

fn string<'a>(input: &mut Bytes<'a>) -> Option<&'a [u8]> {
    let len = input.size(4).ok()?;
    if len == 0 || len > 128 {
        return None;
    }
    let text = input.take(len).ok()?;
    text.iter()
        .all(|byte| byte.is_ascii_graphic() || *byte == b' ')
        .then_some(text)
}

fn guid(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 36
        || !bytes.iter().enumerate().all(|(index, value)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                *value == b'-'
            } else {
                value.is_ascii_hexdigit()
            }
        })
    {
        return None;
    }
    Some(std::str::from_utf8(bytes).ok()?.to_ascii_uppercase())
}

pub(super) fn world_guid(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 72 || bytes.chunks_exact(2).any(|pair| pair[1] != 0) {
        return None;
    }
    guid(&bytes.iter().copied().step_by(2).collect::<Vec<_>>())
}

fn merge(palette: &mut Palette, id: String, color: Option<Rgb>) {
    palette
        .entry(id)
        .and_modify(|prior| {
            if *prior != color {
                *prior = None;
            }
        })
        .or_insert(color);
}
