use super::maya_ascii::length_unit;
use crate::formats::input::{padded_text, Budget, Bytes, Parse, Stop};
use crate::formats::metadata::MayaMetadata;
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{Finding, Status, Verdict, WarningCode};

const MAX_KEYS: usize = 128;
const SCENE_SUFFIXES: &[&str] = &[".ma", ".mb"];

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "native/maya-binary",
        label: "Maya binary scene",
        suffixes: &[".mb"],
    }],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    let maya = match input.head {
        [b'F', b'O', b'R', b'4', _, _, _, _, rest @ ..] => rest.starts_with(b"Maya"),
        [b'F', b'O', b'R', b'8', rest @ ..] => {
            rest.get(12..).is_some_and(|rest| rest.starts_with(b"Maya"))
        }
        _ => false,
    };
    Signal::when(maya, "the Maya binary group header is missing")
}

struct Chunk<'a> {
    tag: [u8; 4],
    body: &'a [u8],
}

impl<'a> Chunk<'a> {
    fn is_group(&self) -> bool {
        matches!(
            &self.tag,
            b"FOR4" | b"FOR8" | b"LIS4" | b"LIS8" | b"CAT4" | b"CAT8"
        )
    }

    fn group(&self) -> Option<([u8; 4], &'a [u8])> {
        let tag = self.body.get(..4)?;
        Some(([tag[0], tag[1], tag[2], tag[3]], &self.body[4..]))
    }
}

fn valid_tag(raw: &[u8]) -> bool {
    raw.len() == 4
        && raw
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_'))
}

fn chunks<'a>(bytes: &'a [u8], wide: bool, limit: usize) -> Parse<Vec<Chunk<'a>>> {
    let unit = if wide { 8 } else { 4 };
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if !valid_tag(&bytes[at..bytes.len().min(at + 4)]) {
            let padding = at.next_multiple_of(unit).max(at + 4).min(bytes.len());
            if bytes[at..padding].iter().all(|byte| *byte == 0) && padding - at <= unit {
                at = padding;
                continue;
            }
            return Err(Stop::invalid("a Maya binary chunk header is damaged"));
        }
        if found.len() == limit {
            return Err(Stop::limit("the Maya binary file has too many chunks"));
        }
        let mut input = Bytes::with_order(bytes, true).at(at);
        let raw = input.take(4)?;
        let tag = [raw[0], raw[1], raw[2], raw[3]];
        input.skip(if wide { 4 } else { 0 })?;
        let size = input.size(unit)?;
        let body = input.take(size)?;
        found.push(Chunk { tag, body });
        at = input.position();
        let aligned = at.next_multiple_of(unit).min(bytes.len());
        if bytes[at..aligned].iter().all(|byte| *byte == 0) {
            at = aligned;
        }
    }
    Ok(found)
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let wide = input.bytes.starts_with(b"FOR8");
    let limit = budget.limits.nodes;
    let outer = match chunks(input.bytes, wide, limit) {
        Ok(outer) => outer,
        Err(stop) => {
            budget.note(stop);
            let metadata = MayaMetadata {
                encoding: "binary",
                ..MayaMetadata::default()
            };
            let finding = Finding::new("native/maya-binary", metadata).status(Status::Invalid);
            return Ok(Verdict::Candidate(finding));
        }
    };
    let root = outer.first().and_then(Chunk::group);
    let Some((_, body)) = root.filter(|(kind, _)| kind == b"Maya") else {
        return Ok(Verdict::Rejected("the Maya binary group header is missing"));
    };
    let mut scene = Scene::default();
    scene.metadata.encoding = "binary";
    if let Err(stop) = scene.read(body, wide, limit, budget) {
        budget.note(stop);
    }
    if !scene.header {
        return Ok(Verdict::Rejected("the Maya binary header group is missing"));
    }
    if scene.metadata.script_nodes > 0 {
        budget.warn(
            WarningCode::InertScript,
            "script nodes are listed and were not run",
        );
    }
    budget.warn(
        WarningCode::ProviderMissing,
        "node names, the scene graph and geometry need a Maya reader",
    );
    let references = input.resolve_all(scene.recorded, budget);
    let finding = Finding::new("native/maya-binary", scene.metadata)
        .version(scene.version)
        .status(Status::Partial)
        .length_unit(scene.length)
        .references(references);
    Ok(Verdict::Confirmed(finding))
}

#[derive(Default)]
struct Scene {
    metadata: MayaMetadata,
    version: Option<String>,
    length: Option<String>,
    header: bool,
    recorded: Vec<(&'static str, String)>,
}

impl Scene {
    fn read(&mut self, body: &[u8], wide: bool, limit: usize, budget: &Budget) -> Parse<()> {
        for chunk in chunks(body, wide, limit)? {
            budget.check_time()?;
            if &chunk.tag == b"FREF" {
                self.reference(chunk.body);
            }
            if !chunk.is_group() {
                continue;
            }
            let Some((kind, body)) = chunk.group() else {
                continue;
            };
            match &kind {
                b"HEAD" => {
                    self.header = true;
                    for field in chunks(body, wide, limit)? {
                        self.field(&field);
                    }
                }
                b"FREF" | b"FRDI" => {
                    for field in chunks(body, wide, limit)? {
                        self.reference(field.body);
                    }
                }
                b"CONN" | b"CONS" => {}
                _ => {
                    self.metadata.node_count += 1;
                    if &kind == b"SCRP" {
                        self.metadata.script_nodes += 1;
                    }
                    let name = String::from_utf8_lossy(&kind).trim().to_string();
                    let types = &mut self.metadata.node_types;
                    if types.len() < MAX_KEYS || types.contains_key(&name) {
                        *types.entry(name).or_default() += 1;
                    }
                }
            }
        }
        Ok(())
    }

    fn field(&mut self, chunk: &Chunk) {
        let text = padded_text(chunk.body);
        match &chunk.tag {
            b"VERS" => self.version = Some(text).filter(|text| !text.is_empty()),
            b"LUNI" => self.length = length_unit(&text),
            b"AUNI" => self.metadata.angle_unit = Some(text).filter(|text| !text.is_empty()),
            b"TUNI" => self.metadata.time_unit = Some(text).filter(|text| !text.is_empty()),
            b"FINF" | b"PLUG" => {
                let mut parts = chunk.body.split(|byte| *byte == 0).map(padded_text);
                let key = parts.next().unwrap_or_default();
                let value = parts.next().unwrap_or_default();
                let map = if &chunk.tag == b"FINF" {
                    &mut self.metadata.file_info
                } else {
                    &mut self.metadata.required_plugins
                };
                if !key.is_empty() && map.len() < MAX_KEYS {
                    map.insert(key, value);
                }
            }
            _ => {}
        }
    }

    fn reference(&mut self, body: &[u8]) {
        for raw in body.split(|byte| *byte == 0) {
            let Ok(path) = std::str::from_utf8(raw) else {
                continue;
            };
            let lower = path.to_ascii_lowercase();
            if SCENE_SUFFIXES.iter().any(|suffix| lower.ends_with(suffix)) {
                self.recorded.push(("maya_scene", path.to_string()));
            }
        }
    }
}
