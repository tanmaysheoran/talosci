use std::collections::HashSet;
use std::ops::Range;

use super::regions::{Regions, MIN_ISOLATED_BYTES};

const MAX_RECORDS: usize = 1_048_576;
const MAX_RECORD_BYTES: usize = 8 * 1024 * 1024;
const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

pub(super) fn is_step(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(UTF8_BOM)
        .unwrap_or(bytes)
        .starts_with(b"ISO-10303-21;")
}

pub(super) fn is_maya(bytes: &[u8]) -> bool {
    bytes.starts_with(b"//Maya ASCII ")
}

pub(super) fn step(bytes: &[u8]) -> Option<Regions> {
    let mut input = Statements {
        bytes,
        at: if bytes.starts_with(UTF8_BOM) {
            UTF8_BOM.len()
        } else {
            0
        },
        step: true,
    };
    let mut regions = Regions::default();
    for expected in [b"ISO-10303-21".as_slice(), b"HEADER"] {
        if input.required()?.1 != expected {
            return None;
        }
    }
    for expected in [b"FILE_DESCRIPTION".as_slice(), b"FILE_NAME", b"FILE_SCHEMA"] {
        call(input.required()?.1, expected)?;
    }
    for _ in 0..MAX_RECORDS {
        let (range, record) = input.required()?;
        if record == b"ENDSEC" {
            break;
        }
        call(record, word(record))?;
        regions.records.push(range.start);
    }
    let (range, record) = input.required()?;
    if record != b"DATA" {
        return None;
    }
    regions.breaks.push(range.start);
    let mut entities = HashSet::new();
    for _ in 0..MAX_RECORDS - regions.records.len() {
        let (range, record) = input.required()?;
        if record == b"ENDSEC" {
            if input.required()?.1 != b"END-ISO-10303-21"
                || input.next()?.is_some()
                || entities.is_empty()
            {
                return None;
            }
            regions.breaks.push(range.start);
            return Some(regions);
        }
        let entity = record.strip_prefix(b"#")?;
        let id = entity.iter().take_while(|b| b.is_ascii_digit()).count();
        if id == 0 || id > 20 {
            return None;
        }
        let handle = std::str::from_utf8(&entity[..id])
            .ok()?
            .parse::<u64>()
            .ok()?;
        if handle == 0 || !entities.insert(handle) {
            return None;
        }
        let value = entity[id..]
            .trim_ascii_start()
            .strip_prefix(b"=")?
            .trim_ascii_start();
        if !value.starts_with(b"(") {
            call(value, word(value))?;
        } else if !value.ends_with(b")") {
            return None;
        }
        record_start(&mut regions, range);
    }
    None
}

fn word(record: &[u8]) -> &[u8] {
    let end = record
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
        .count();
    &record[..end]
}

fn call(record: &[u8], expected: &[u8]) -> Option<()> {
    let body = record.strip_prefix(expected)?.trim_ascii_start();
    (!expected.is_empty()
        && expected[0].is_ascii_alphabetic()
        && body.starts_with(b"(")
        && body.ends_with(b")"))
    .then_some(())
}

pub(super) fn maya(bytes: &[u8]) -> Option<Regions> {
    let mut input = Statements {
        bytes,
        at: 0,
        step: false,
    };
    let mut regions = Regions::default();
    let mut version = false;
    let mut nodes = false;
    for _ in 0..MAX_RECORDS {
        let Some((range, statement)) = input.next()? else {
            return (version && nodes).then_some(regions);
        };
        let command = word(statement);
        if command.is_empty() || !command[0].is_ascii_alphabetic() {
            return None;
        }
        let args = statement.get(command.len()..)?;
        if !args.is_empty() && !args[0].is_ascii_whitespace() {
            return None;
        }
        let args = args.trim_ascii();
        if command == b"requires" {
            version |= args.strip_prefix(b"maya").is_some_and(|version| {
                version.first().is_some_and(u8::is_ascii_whitespace)
                    && version.trim_ascii().starts_with(b"\"")
                    && version.ends_with(b"\"")
            });
        }
        if command == b"createNode" {
            if !version || word(args).is_empty() {
                return None;
            }
            nodes = true;
        }
        record_start(&mut regions, range);
    }
    None
}

fn record_start(regions: &mut Regions, range: Range<usize>) {
    if range.len() >= MIN_ISOLATED_BYTES {
        regions.payloads.push(range);
    } else {
        regions.records.push(range.start);
    }
}

struct Statements<'a> {
    bytes: &'a [u8],
    at: usize,
    step: bool,
}

impl<'a> Statements<'a> {
    fn required(&mut self) -> Option<(Range<usize>, &'a [u8])> {
        self.next()?.take()
    }

    fn next(&mut self) -> Option<Option<(Range<usize>, &'a [u8])>> {
        while let Some(byte) = self.bytes.get(self.at) {
            if byte.is_ascii_whitespace() {
                self.at += 1;
            } else if !self.comment()? {
                break;
            }
        }
        let start = self.at;
        if start == self.bytes.len() {
            return Some(None);
        }
        let mut nesting = 0usize;
        while let Some(&byte) = self.bytes.get(self.at) {
            if self.at - start >= MAX_RECORD_BYTES {
                return None;
            }
            if byte == b'/' && self.comment()? {
                continue;
            }
            self.at += 1;
            match byte {
                b'\'' | b'"' => self.quoted(byte, start)?,
                b'(' if self.step => {
                    nesting += 1;
                    if nesting > 128 {
                        return None;
                    }
                }
                b')' if self.step => nesting = nesting.checked_sub(1)?,
                b';' if nesting == 0 => {
                    let record = self.bytes[start..self.at - 1].trim_ascii_end();
                    return (!record.is_empty()).then_some(Some((start..self.at, record)));
                }
                b';' => return None,
                0..=31 if !byte.is_ascii_whitespace() => return None,
                _ => {}
            }
        }
        None
    }

    fn quoted(&mut self, quote: u8, start: usize) -> Option<()> {
        while let Some(&byte) = self.bytes.get(self.at) {
            if self.at - start >= MAX_RECORD_BYTES || byte == 0 {
                return None;
            }
            self.at += 1;
            if byte == b'\\' && !self.step {
                self.at += 1;
            } else if byte == quote {
                if !self.step || quote != b'\'' || self.bytes.get(self.at) != Some(&quote) {
                    return Some(());
                }
                self.at += 1;
            }
        }
        None
    }

    fn comment(&mut self) -> Option<bool> {
        let rest = self.bytes.get(self.at..)?;
        let max = rest.len().min(MAX_RECORD_BYTES);
        if rest.starts_with(b"/*") {
            self.at += rest[2..max].windows(2).position(|bytes| bytes == b"*/")? + 4;
        } else if !self.step && rest.starts_with(b"//") {
            let length = rest[..max]
                .iter()
                .position(|byte| *byte == b'\n')
                .unwrap_or(max);
            if length == max && max < rest.len() {
                return None;
            }
            self.at += length;
        } else {
            return Some(false);
        }
        Some(true)
    }
}
