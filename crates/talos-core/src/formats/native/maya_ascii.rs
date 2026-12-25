use crate::formats::input::{find, Budget, Parse, Stop};
use crate::formats::metadata::MayaMetadata;
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const HEADER: &[u8] = b"//Maya ASCII ";
const KEPT_WORDS: usize = 64;
const MAX_KEYS: usize = 128;
const TIME_CHECK_STATEMENTS: usize = 4_096;
const LENGTH_UNITS: &[(&str, &str)] = &[
    ("millimeter", "mm"),
    ("centimeter", "cm"),
    ("meter", "m"),
    ("kilometer", "km"),
    ("inch", "in"),
    ("foot", "ft"),
    ("yard", "yd"),
    ("mile", "mi"),
];

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "native/maya-ascii",
        label: "Maya ASCII scene",
        suffixes: &[".ma"],
    }],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    Signal::when(
        input.head.starts_with(HEADER),
        "the Maya ASCII header is missing",
    )
}

#[derive(Debug, PartialEq, Eq)]
enum Word<'a> {
    Bare(&'a str),
    Quoted(String),
}

impl Word<'_> {
    fn text(&self) -> &str {
        match self {
            Self::Bare(text) => text,
            Self::Quoted(text) => text,
        }
    }
}

struct Statements<'a> {
    bytes: &'a [u8],
    pos: usize,
    count: usize,
}

impl<'a> Statements<'a> {
    fn next(&mut self, words: &mut Vec<Word<'a>>, budget: &Budget) -> Parse<bool> {
        words.clear();
        self.count += 1;
        if self.count % TIME_CHECK_STATEMENTS == 0 {
            budget.check_time()?;
        }
        let mut empty = true;
        loop {
            self.skip_blank()?;
            let Some(&first) = self.bytes.get(self.pos) else {
                if empty {
                    return Ok(false);
                }
                return Err(Stop::invalid("the last Maya statement is incomplete"));
            };
            empty = false;
            if first == b';' {
                self.pos += 1;
                return Ok(true);
            }
            let start = self.pos;
            let word = if first == b'"' {
                self.quoted(budget.limits.record_bytes)?;
                (words.len() < KEPT_WORDS).then(|| {
                    let raw = &self.bytes[start + 1..self.pos - 1];
                    Word::Quoted(unescape(&String::from_utf8_lossy(raw)))
                })
            } else {
                let rest = &self.bytes[start..];
                let stop = |byte: &u8| byte.is_ascii_whitespace() || matches!(byte, b';' | b'"');
                self.pos += rest.iter().position(stop).unwrap_or(rest.len());
                let raw = &self.bytes[start..self.pos];
                (words.len() < KEPT_WORDS)
                    .then(|| Word::Bare(std::str::from_utf8(raw).unwrap_or("")))
            };
            words.extend(word);
        }
    }

    fn skip_blank(&mut self) -> Parse<()> {
        loop {
            let rest = &self.bytes[self.pos..];
            let blank = rest.iter().position(|byte| !byte.is_ascii_whitespace());
            self.pos += blank.unwrap_or(rest.len());
            let rest = &self.bytes[self.pos..];
            if rest.starts_with(b"//") {
                self.pos += find(rest, b"\n").unwrap_or(rest.len());
            } else if rest.starts_with(b"/*") {
                let end = find(rest, b"*/");
                self.pos += end.ok_or_else(|| Stop::invalid("a Maya comment is not closed"))? + 2;
            } else {
                return Ok(());
            }
        }
    }

    fn quoted(&mut self, limit: usize) -> Parse<()> {
        let start = self.pos + 1;
        let mut at = start;
        loop {
            match self.bytes.get(at) {
                None => return Err(Stop::invalid("a Maya string is not closed")),
                Some(b'"') => break,
                Some(b'\\') => at += 2,
                Some(_) => at += 1,
            }
            if at - start > limit {
                return Err(Stop::limit("a Maya string is too long"));
            }
        }
        self.pos = at + 1;
        Ok(())
    }
}

fn unescape(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        output.push(match character {
            '\\' => match characters.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(other) => other,
                None => '\\',
            },
            other => other,
        });
    }
    output
}

fn flag<'a>(words: &'a [Word], names: [&str; 2]) -> Option<&'a str> {
    let at = words
        .iter()
        .position(|word| matches!(word, Word::Bare(text) if names.contains(text)))?;
    words.get(at + 1).map(Word::text)
}

/// Normalize Maya's long and short length unit names.
pub fn length_unit(name: &str) -> Option<String> {
    let mut units = LENGTH_UNITS.iter();
    let found = units.find(|(long, short)| name == *long || name == *short);
    found.map(|(_, short)| short.to_string())
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let line = input.bytes.split(|byte| *byte == b'\n').next();
    let line = String::from_utf8_lossy(line.unwrap_or_default()).into_owned();
    let version = line
        .strip_prefix("//Maya ASCII ")
        .and_then(|rest| rest.trim_end().strip_suffix(" scene"))
        .map(sanitize);
    let Some(version) = version else {
        return Ok(Verdict::Rejected("the Maya ASCII header is malformed"));
    };
    let mut scene = Scene::default();
    scene.metadata.encoding = "ascii";
    scene.metadata.connections = Some(0);
    let mut statements = Statements {
        bytes: input.bytes,
        pos: 0,
        count: 0,
    };
    let mut status = Status::Ok;
    let mut words = Vec::new();
    loop {
        match statements.next(&mut words, budget) {
            Ok(true) => scene.statement(&words, budget),
            Ok(false) => break,
            Err(stop) => {
                budget.note(stop);
                status = Status::Partial;
                break;
            }
        }
    }
    if !scene.recognized {
        return Ok(Verdict::Rejected("the file has no Maya scene statements"));
    }
    if scene.metadata.script_nodes > 0 {
        budget.warn(
            WarningCode::InertScript,
            "script nodes are listed and were not run",
        );
    }
    let references = input.resolve_all(scene.recorded, budget);
    let finding = Finding::new("native/maya-ascii", scene.metadata)
        .version(Some(version))
        .status(status)
        .length_unit(scene.length)
        .references(references);
    Ok(Verdict::Confirmed(finding))
}

#[derive(Default)]
struct Scene {
    metadata: MayaMetadata,
    recorded: Vec<(&'static str, String)>,
    length: Option<String>,
    recognized: bool,
    node: String,
}

impl Scene {
    fn statement(&mut self, words: &[Word], budget: &Budget) {
        let Some(Word::Bare(command)) = words.first() else {
            return;
        };
        let limit = budget.limits.listed_items;
        let quoted: Vec<&str> = words
            .iter()
            .filter(|word| matches!(word, Word::Quoted(_)))
            .map(Word::text)
            .collect();
        self.recognized |= matches!(*command, "requires" | "createNode" | "currentUnit");
        match *command {
            "requires" => {
                if let [.., name, version] = quoted[..] {
                    insert(&mut self.metadata.required_plugins, name, version);
                }
            }
            "fileInfo" => {
                if let [name, value] = quoted[..] {
                    insert(&mut self.metadata.file_info, name, value);
                }
            }
            "currentUnit" => {
                self.length = flag(words, ["-l", "-linear"]).and_then(length_unit);
                self.metadata.angle_unit = flag(words, ["-a", "-angle"]).map(sanitize);
                self.metadata.time_unit = flag(words, ["-t", "-time"]).map(sanitize);
            }
            "createNode" => {
                let kind = words.get(1).map(Word::text).unwrap_or_default();
                let name = flag(words, ["-n", "-name"]).unwrap_or_default();
                self.metadata.node_count += 1;
                let types = &mut self.metadata.node_types;
                if types.len() < MAX_KEYS || types.contains_key(kind) {
                    *types.entry(sanitize(kind)).or_default() += 1;
                }
                match kind {
                    "transform" => self.metadata.transforms.push(|| sanitize(name), limit),
                    "mesh" => self.metadata.meshes.push(|| sanitize(name), limit),
                    "script" => self.metadata.script_nodes += 1,
                    _ => {}
                }
                self.node = kind.to_string();
            }
            "connectAttr" => *self.metadata.connections.get_or_insert(0) += 1,
            "file" => self.record("maya_scene", quoted.last(), budget),
            "setAttr" => {
                let attribute = quoted.first().copied().unwrap_or_default();
                let texture = matches!(attribute, ".ftn" | ".fileTextureName");
                if self.node == "file" && texture && quoted.len() > 1 {
                    self.record("texture", quoted.last(), budget);
                }
            }
            _ => {}
        }
    }

    fn record(&mut self, role: &'static str, path: Option<&&str>, budget: &Budget) {
        let Some(path) = path.filter(|path| !path.is_empty()) else {
            return;
        };
        let entry = (role, path.to_string());
        if self.recorded.len() <= budget.limits.references && !self.recorded.contains(&entry) {
            self.recorded.push(entry);
        }
    }
}

fn insert(map: &mut std::collections::BTreeMap<String, String>, key: &str, value: &str) {
    if map.len() < MAX_KEYS {
        map.insert(sanitize(key), sanitize(value));
    }
}
