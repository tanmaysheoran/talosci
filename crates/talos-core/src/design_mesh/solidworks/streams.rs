use std::collections::BTreeMap;

use crate::formats::container::cfb::{self, CompoundFile};
use crate::formats::container::compression::unzlib;
use crate::formats::container::inflate::inflate;
use crate::formats::container::xml::{decode, Event, Reader};
use crate::formats::input::{Budget, Limits, Stop};
use crate::formats::solidworks_blocks::next_header;

use super::super::MAX_INPUT;

const MAX_MEMBER: usize = 32 << 20;
pub(super) const MAX_PREVIEW_BYTES: usize = 8 << 20;
const DRAWING: &str = "DWG/DWG_HEADER";
const DOC_STREAMS: &[&str] = &[
    "isolidworksinformation.xml",
    "swxmlcontents",
    "swdoccontentmgr",
    "header2",
];
const DISP_NAMES: &[&str] = &[
    "displaylists__zip",
    "displaylists__zlb",
    "displaylists",
    "facetessellations",
    "tessellation",
];

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Scene,
    Preview,
    Refs,
}

pub(super) type Named = (String, Vec<u8>);

#[derive(Default)]
pub(super) struct Extracted {
    pub(super) container: &'static str,
    pub(super) config_count: usize,
    pub(super) drawing: bool,
    pub(super) display_streams: Vec<Named>,
    pub(super) partition_streams: Vec<Named>,
    pub(super) custom_properties: BTreeMap<String, String>,
    pub(super) preview_png: Option<Vec<u8>>,
    pub(super) preview_dib: Option<Vec<u8>>,
    pub(super) ref_streams: Vec<Named>,
}

fn sw_limits() -> Limits {
    Limits {
        expanded_bytes: 64 << 20,
        member_bytes: MAX_MEMBER as u64,
        archive_entries: 4_096,
        nodes: 4_096,
        ..Limits::default()
    }
}

fn base_lower(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}
fn strip_zip(name: &str) -> &str {
    name.strip_suffix("__zip")
        .or_else(|| name.strip_suffix("__zlb"))
        .unwrap_or(name)
}
fn is_doc(name: &str) -> bool {
    name.split('/').any(|p| {
        DOC_STREAMS.contains(&p.to_ascii_lowercase().as_str())
            || p.strip_prefix("_MO_VERSION_")
                .is_some_and(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit()))
    })
}
fn is_display(path: &str) -> bool {
    let b = base_lower(path);
    DISP_NAMES.contains(&b.as_str())
        || (b.starts_with("config-") && strip_zip(&b).ends_with("-displaylists"))
}
fn is_partition(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    let s = strip_zip(&l);
    s == "contents/partition"
        || (s.starts_with("contents/config-") && s.ends_with("-partition"))
        || l.starts_with("contents/body")
        || l.starts_with("thirdptystore/")
}
fn is_props(p: &str) -> bool {
    p.eq_ignore_ascii_case("docprops/custom.xml")
}
fn wanted(n: &str, mode: Mode) -> bool {
    match mode {
        Mode::Scene => {
            is_display(n) || is_partition(n) || is_props(n) || n.eq_ignore_ascii_case(DRAWING)
        }
        Mode::Preview => matches!(base_lower(n).as_str(), "previewpng" | "preview"),
        Mode::Refs => {
            matches!(base_lower(n).as_str(), "header2" | "swxmlcontents")
                || n.to_ascii_lowercase().starts_with("contents/")
        }
    }
}
fn stop_msg(stop: Stop) -> String {
    match stop {
        Stop::Limit(m) | Stop::Invalid(m) | Stop::Unsupported(m) => m,
    }
}

fn decompress_maybe(name: &str, raw: Vec<u8>, budget: &mut Budget) -> Result<Vec<u8>, String> {
    let l = name.to_ascii_lowercase();
    if !l.ends_with("__zip") && !l.ends_with("__zlb") {
        return Ok(raw);
    }
    let zlib = raw.len() >= 2
        && u16::from_be_bytes([raw[0], raw[1]]) % 31 == 0
        && (raw[0] & 15) == 8
        && (raw[1] & 0x20) == 0;
    if zlib {
        return match unzlib(&raw, MAX_MEMBER, budget) {
            Ok(out) => Ok(out),
            Err(Stop::Limit(m)) => Err(m),
            Err(_) => Ok(raw),
        };
    }
    let lim = budget
        .allowance(raw.len() as u64)
        .map_err(stop_msg)?
        .min(MAX_MEMBER);
    match inflate(&raw, lim) {
        Ok((out, _)) => {
            budget.consume(out.len());
            Ok(out)
        }
        Err(Stop::Limit(m)) => Err(m),
        Err(_) => Ok(raw),
    }
}

fn count_cfg(name: &str, cnt: &mut usize) {
    let l = name.to_ascii_lowercase();
    if l.strip_prefix("contents/config-")
        .is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit()))
    {
        *cnt += 1;
    }
}

fn load_streams(
    bytes: &[u8],
    mode: Mode,
    budget: &mut Budget,
) -> Result<(&'static str, usize, Vec<Named>), String> {
    if bytes.len() > MAX_INPUT {
        return Err("SOLIDWORKS input exceeds the 32 MiB limit".into());
    }
    let mut cfgs = 0usize;
    if cfb::has_signature(bytes) {
        let file = CompoundFile::open(bytes, budget).map_err(stop_msg)?;
        if !file.entries.iter().any(|e| !e.storage && is_doc(&e.path)) {
            return Err("OLE container has no SOLIDWORKS document streams".into());
        }
        let mut streams = Vec::new();
        for entry in file.entries.iter().filter(|e| !e.storage) {
            count_cfg(&entry.path, &mut cfgs);
            if wanted(&entry.path, mode) {
                let d = file.read(entry, budget).map_err(stop_msg)?;
                streams.push((entry.path.clone(), d));
            }
        }
        return Ok(("compound_file", cfgs, streams));
    }
    let mut blocks = Vec::new();
    let mut at = 0;
    while let Some(block) = next_header(bytes, &mut at, budget).map_err(stop_msg)? {
        if blocks.len() == budget.limits.archive_entries {
            return Err("the SOLIDWORKS file has too many block headers".into());
        }
        blocks.push(block);
    }
    if blocks.is_empty() {
        return Err("unrecognized SOLIDWORKS container format".into());
    }
    let (proof_index, rotation, proof) = blocks
        .iter()
        .enumerate()
        .find_map(|(index, block)| {
            let rotation = (0..8).find(|&r| block.name(r).is_some_and(|name| is_doc(&name)))?;
            let proof = block.read_verified(budget).ok()?;
            Some((index, rotation, proof))
        })
        .ok_or("block container has no verified SOLIDWORKS document stream")?;
    let mut proof = Some(proof);
    let mut streams = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let Some(name) = block.name(rotation) else {
            continue;
        };
        count_cfg(&name, &mut cfgs);
        if !wanted(&name, mode) {
            continue;
        }
        let data = if index == proof_index {
            proof.take()
        } else {
            block.read_verified(budget).ok()
        };
        if let Some(data) = data {
            streams.push((name, data));
        }
    }
    Ok(("block_container", cfgs, streams))
}

pub(super) fn extract(bytes: &[u8], mode: Mode) -> Result<Extracted, String> {
    let limits = sw_limits();
    let mut budget = Budget::new(&limits);
    let (container, config_count, raw_streams) = load_streams(bytes, mode, &mut budget)?;
    let mut out = Extracted {
        container,
        config_count,
        ..Extracted::default()
    };
    for (name, data) in raw_streams {
        match mode {
            Mode::Preview => {
                if data.len() <= MAX_PREVIEW_BYTES {
                    match base_lower(&name).as_str() {
                        "previewpng" => out.preview_png = Some(data),
                        "preview" => out.preview_dib = Some(data),
                        _ => {}
                    }
                }
            }
            Mode::Refs => {
                let d = decompress_maybe(&name, data, &mut budget)?;
                out.ref_streams.push((name, d));
            }
            Mode::Scene if name.eq_ignore_ascii_case(DRAWING) => out.drawing = true,
            Mode::Scene if is_props(&name) => {
                out.custom_properties = parse_props(&data, &budget).unwrap_or_default();
            }
            Mode::Scene => {
                let (df, pf) = (is_display(&name), is_partition(&name));
                let d = decompress_maybe(&name, data, &mut budget)?;
                if df {
                    out.display_streams.push((name.clone(), d.clone()));
                }
                if pf {
                    out.partition_streams.push((name, d));
                }
            }
        }
    }
    Ok(out)
}

fn clean(raw: &str, max: usize) -> String {
    let s: String = raw.chars().filter(|c| !c.is_control()).take(max).collect();
    s.trim().into()
}

fn parse_props(raw: &[u8], budget: &Budget) -> Result<BTreeMap<String, String>, String> {
    let text = decode(raw).map_err(stop_msg)?;
    let (mut reader, mut props, mut key, mut val) =
        (Reader::new(&text), BTreeMap::new(), None, String::new());
    while let Some(ev) = reader.next(budget).map_err(stop_msg)? {
        match ev {
            Event::Start { ref name, .. } if name.rsplit(':').next() == Some("property") => {
                key = ev.attribute("name").map(|s| clean(s, 512));
                val.clear();
            }
            Event::Text(t) if key.is_some() && val.len() < 4096 => val.push_str(&t),
            Event::End { ref name } if name.rsplit(':').next() == Some("property") => {
                if let Some(k) = key.take().filter(|k| !k.is_empty() && props.len() < 128) {
                    props.insert(k, clean(&val, 4096));
                }
                val.clear();
            }
            _ => {}
        }
    }
    Ok(props)
}
