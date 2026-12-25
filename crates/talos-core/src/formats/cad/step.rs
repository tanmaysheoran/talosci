use std::collections::BTreeSet;

use super::part21::{decode_text, Lexer, Token};
use crate::formats::input::{Budget, Parse, Stop};
use crate::formats::metadata::StepMetadata;
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const MAX_TRACKED_ID: u64 = 1 << 29;
const SOLIDS: &[&str] = &[
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "FACETED_BREP",
    "TRIANGULATED_FACE_SET",
];

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "cad/step",
        label: "STEP Part 21",
        suffixes: &[".step", ".stp", ".p21"],
    }],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    let head = input
        .head
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(input.head);
    let head = head.trim_ascii_start();
    if head.starts_with(b"ISO-10303-21") || (input.hinted && head.starts_with(b"/*")) {
        Signal::Plausible
    } else {
        Signal::Mismatch("the STEP exchange header is missing")
    }
}

#[derive(Default)]
struct IdSet {
    words: Vec<u64>,
    skipped: bool,
}

impl IdSet {
    fn insert(&mut self, id: u64) {
        if id >= MAX_TRACKED_ID {
            self.skipped = true;
            return;
        }
        let word = (id / 64) as usize;
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= 1 << (id % 64);
    }

    fn missing_from(&self, defined: &Self) -> u64 {
        let present = |at: usize| defined.words.get(at).copied().unwrap_or(0);
        let words = self.words.iter().enumerate();
        words
            .map(|(at, word)| u64::from((word & !present(at)).count_ones()))
            .sum()
    }
}

#[derive(Default)]
struct Scan {
    metadata: StepMetadata,
    units: BTreeSet<String>,
    recorded: Vec<(&'static str, String)>,
    defined: IdSet,
    used: IdSet,
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let bytes = input
        .bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(input.bytes);
    let mut lexer = Lexer::new(bytes);
    let mut tokens = Vec::new();
    lexer.record(&mut tokens, budget)?;
    if tokens != [Token::Word("ISO-10303-21")] {
        return Ok(Verdict::Rejected("the STEP exchange header is missing"));
    }
    let mut scan = Scan::default();
    let complete = scan.run(&mut lexer, &mut tokens, budget);
    let schemas = &scan.metadata.schemas;
    if schemas.is_empty() {
        complete?;
        return Ok(Verdict::Rejected("the STEP header declares no schema"));
    }
    if schemas.iter().any(|schema| schema.starts_with("IFC")) {
        return Ok(Verdict::Rejected(
            "the exchange file declares an IFC schema",
        ));
    }
    if schemas
        .iter()
        .any(|schema| schema.contains("INTEGRATED_CNC"))
    {
        return Ok(Verdict::Rejected(
            "the exchange file declares a STEP-NC schema",
        ));
    }
    let version = schemas.first().map(|schema| {
        let end = schema.find([' ', '{']).unwrap_or(schema.len());
        schema[..end].to_string()
    });
    let mut status = Status::Ok;
    if let Err(stop) = complete {
        budget.note(stop);
        status = Status::Partial;
    }
    if scan.used.skipped || scan.defined.skipped {
        budget.warn(
            WarningCode::Limit,
            "some entity numbers are too large to check",
        );
    }
    scan.metadata.dangling_references = scan.used.missing_from(&scan.defined);
    if scan.metadata.dangling_references > 0 && status == Status::Ok {
        budget.warn(
            WarningCode::InvalidRecord,
            "some entity references have no record",
        );
        status = Status::Partial;
    }
    if scan.units.len() > 1 {
        let units: Vec<_> = scan.units.iter().map(String::as_str).collect();
        let text = format!("several length units are declared: {}", units.join(", "));
        budget.warn(WarningCode::Ambiguous, text);
    }
    let unit = scan.units.pop_first().filter(|_| scan.units.is_empty());
    let references = input.resolve_all(scan.recorded, budget);
    Ok(Verdict::Confirmed(
        Finding::new("cad/step", scan.metadata)
            .version(version)
            .status(status)
            .length_unit(unit)
            .references(references),
    ))
}

impl Scan {
    fn run<'a>(
        &mut self,
        lexer: &mut Lexer<'a>,
        tokens: &mut Vec<Token<'a>>,
        budget: &Budget,
    ) -> Parse<()> {
        let mut section = "";
        while lexer.record(tokens, budget)? {
            match tokens.as_slice() {
                [Token::Word("END-ISO-10303-21")] => return Ok(()),
                [Token::Word("ENDSEC")] => section = "",
                [Token::Word(name @ ("HEADER" | "DATA" | "ANCHOR" | "REFERENCE")), ..]
                    if section.is_empty() =>
                {
                    section = name
                }
                [Token::Word(name), body @ ..] if section == "HEADER" => self.header(name, body),
                [Token::Id(id), Token::Other(b'='), body @ ..] => {
                    self.defined.insert(*id);
                    match (section, body) {
                        ("DATA", _) => self.entity(body, budget),
                        ("REFERENCE", [Token::Resource(target)]) => {
                            let file = target.split('#').next().unwrap_or_default();
                            self.record("step_reference", file.to_string(), budget);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Err(Stop::invalid("the STEP file has no end marker"))
    }

    fn header(&mut self, name: &str, body: &[Token]) {
        let mut depth = 0;
        let mut position = 0;
        let mut fields = Vec::new();
        for token in body {
            match token {
                Token::Other(b'(') => depth += 1,
                Token::Other(b')') => depth -= 1,
                Token::Other(b',') if depth == 1 => position += 1,
                Token::Text(text) => fields.push((position, sanitize(&decode_text(text)))),
                _ => {}
            }
        }
        let field = |wanted| {
            let found = fields.iter().find(|(position, _)| *position == wanted);
            found
                .map(|(_, text)| text.clone())
                .filter(|text| !text.is_empty())
        };
        match name {
            "FILE_DESCRIPTION" => self.metadata.implementation_level = field(1),
            "FILE_NAME" => {
                let file = field(0);
                let base = |name: String| name.rsplit(['/', '\\']).next().map(str::to_string);
                self.metadata.file_name = file.and_then(base);
                self.metadata.time_stamp = field(1);
                self.metadata.preprocessor = field(4);
                self.metadata.originating_system = field(5);
            }
            "FILE_SCHEMA" => {
                let names = fields.iter().map(|(_, text)| text.to_uppercase());
                self.metadata.schemas = names.take(16).collect();
            }
            _ => {}
        }
    }

    fn entity(&mut self, body: &[Token], budget: &Budget) {
        self.metadata.entities += 1;
        for token in body {
            if let Token::Id(id) = token {
                self.used.insert(*id);
            }
        }
        let first_text = || {
            body.iter().find_map(|token| match token {
                Token::Text(text) => Some(sanitize(&decode_text(text))),
                _ => None,
            })
        };
        match body.first() {
            Some(Token::Word("PRODUCT")) => {
                let mut texts = body.iter().filter_map(|token| match token {
                    Token::Text(text) => Some(*text),
                    _ => None,
                });
                let id = texts.next().unwrap_or_default();
                let name = texts.next().filter(|name| !name.is_empty()).unwrap_or(id);
                let limit = budget.limits.listed_items;
                let name = || sanitize(&decode_text(name));
                self.metadata.products.push(name, limit);
            }
            Some(Token::Word("NEXT_ASSEMBLY_USAGE_OCCURRENCE")) => {
                self.metadata.assembly_occurrences += 1;
            }
            Some(Token::Word(name)) if SOLIDS.contains(name) => self.metadata.solids += 1,
            Some(Token::Word("APPLIED_EXTERNAL_IDENTIFICATION_ASSIGNMENT" | "DOCUMENT_FILE")) => {
                let named = first_text().filter(|name| {
                    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
                    base.rsplit_once('.')
                        .is_some_and(|(stem, _)| !stem.is_empty())
                });
                if let Some(name) = named {
                    self.record("external_document", name, budget);
                }
            }
            Some(Token::Other(b'(')) if body.contains(&Token::Word("LENGTH_UNIT")) => {
                self.units.extend(length_unit(body));
            }
            _ => {}
        }
    }

    fn record(&mut self, role: &'static str, name: String, budget: &Budget) {
        if self.recorded.len() <= budget.limits.references {
            self.recorded.push((role, name));
        }
    }
}

fn length_unit(body: &[Token]) -> Option<String> {
    let at = |wanted| body.iter().position(|token| *token == Token::Word(wanted));
    if let Some(start) = at("CONVERSION_BASED_UNIT") {
        return body[start..].iter().find_map(|token| match token {
            Token::Text(name) => Some(match name.trim().to_ascii_lowercase().as_str() {
                "meter" | "metre" => "m".into(),
                "millimeter" | "millimetre" => "mm".into(),
                unit => sanitize(unit),
            }),
            _ => None,
        });
    }
    let start = at("SI_UNIT")? + 1;
    let end = body[start..]
        .iter()
        .position(|token| *token == Token::Other(b')'))?;
    let mut words = body[start..start + end]
        .iter()
        .filter_map(|token| match token {
            Token::Word(word) => Some(*word),
            _ => None,
        });
    Some(match (words.next()?, words.next()) {
        ("METRE", None) => "m".to_string(),
        ("MILLI", Some("METRE")) => "mm".to_string(),
        ("CENTI", Some("METRE")) => "cm".to_string(),
        ("MICRO", Some("METRE")) => "um".to_string(),
        (prefix, Some("METRE")) => sanitize(&format!("{}metre", prefix.to_lowercase())),
        _ => return None,
    })
}
