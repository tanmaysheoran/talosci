use std::time::{Duration, Instant};

use super::report::{sanitize, Warning, WarningCode};

const MAX_WARNINGS: usize = 64;
const RATIO_FLOOR: u64 = 64 * 1024;

/// Ceilings for one inspection request.
#[derive(Debug, Clone)]
pub struct Limits {
    pub probe_bytes: usize,
    pub input_bytes: u64,
    pub member_bytes: u64,
    pub expanded_bytes: u64,
    pub expansion_ratio: u64,
    pub archive_entries: usize,
    pub archive_layers: u32,
    pub nesting: usize,
    pub record_bytes: usize,
    pub references: usize,
    pub listed_items: usize,
    pub nodes: usize,
    pub wall_time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            probe_bytes: 8 * 1024,
            input_bytes: 256 << 20,
            member_bytes: 256 << 20,
            expanded_bytes: 1 << 30,
            expansion_ratio: 100,
            archive_entries: 10_000,
            archive_layers: 2,
            nesting: 64,
            record_bytes: 1 << 20,
            references: 1_024,
            listed_items: 256,
            nodes: 100_000,
            wall_time: Duration::from_secs(30),
        }
    }
}

/// Why a parser stopped before the end of its input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Limit(String),
    Invalid(String),
    Unsupported(String),
}

impl Stop {
    pub fn limit(message: impl Into<String>) -> Self {
        Self::Limit(message.into())
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported(message.into())
    }
}

pub type Parse<T> = std::result::Result<T, Stop>;

/// Cumulative allowances and warnings for one inspection.
pub struct Budget<'a> {
    pub limits: &'a Limits,
    pub warnings: Vec<Warning>,
    expanded: u64,
    started: Instant,
}

impl<'a> Budget<'a> {
    pub fn new(limits: &'a Limits) -> Self {
        Self {
            limits,
            warnings: Vec::new(),
            expanded: 0,
            started: Instant::now(),
        }
    }

    pub fn warn(&mut self, code: WarningCode, message: impl AsRef<str>) {
        let warning = Warning {
            code,
            message: sanitize(message.as_ref()),
        };
        if self.warnings.len() < MAX_WARNINGS && !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    pub fn note(&mut self, stop: Stop) {
        match stop {
            Stop::Limit(message) => self.warn(WarningCode::Limit, message),
            Stop::Invalid(message) => self.warn(WarningCode::InvalidRecord, message),
            Stop::Unsupported(message) => self.warn(WarningCode::UnsupportedVersion, message),
        }
    }

    /// Keep a parsed value, or record why it is missing.
    pub fn keep<T>(&mut self, result: Parse<T>) -> Option<T> {
        result.map_err(|stop| self.note(stop)).ok()
    }

    pub fn check_time(&self) -> Parse<()> {
        if self.started.elapsed() >= self.limits.wall_time {
            return Err(Stop::limit("the inspection reached its time limit"));
        }
        Ok(())
    }

    /// Largest output a compressed stream of this size may still produce.
    pub fn allowance(&self, compressed: u64) -> Parse<usize> {
        self.check_time()?;
        let ratio = compressed
            .saturating_mul(self.limits.expansion_ratio)
            .max(RATIO_FLOOR);
        let left = self.limits.expanded_bytes.saturating_sub(self.expanded);
        usize::try_from(ratio.min(left).min(self.limits.member_bytes))
            .map_err(|_| Stop::limit("the expanded size exceeds this platform"))
    }

    pub fn consume(&mut self, expanded: usize) {
        self.expanded = self.expanded.saturating_add(expanded as u64);
    }
}

/// Bounds-checked little- or big-endian reader over a byte slice.
#[derive(Clone)]
pub struct Bytes<'a> {
    data: &'a [u8],
    pos: usize,
    big: bool,
}

impl<'a> Bytes<'a> {
    pub fn little(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            big: false,
        }
    }

    pub fn with_order(data: &'a [u8], big: bool) -> Self {
        Self { data, pos: 0, big }
    }

    pub fn at(mut self, pos: usize) -> Self {
        self.pos = pos;
        self
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn take(&mut self, count: usize) -> Parse<&'a [u8]> {
        let end = self
            .pos
            .checked_add(count)
            .filter(|end| *end <= self.data.len())
            .ok_or_else(|| Stop::invalid(format!("truncated record at byte {}", self.pos)))?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn skip(&mut self, count: usize) -> Parse<()> {
        self.take(count).map(|_| ())
    }

    pub fn align(&mut self, unit: usize) -> Parse<()> {
        self.skip(self.pos.next_multiple_of(unit) - self.pos)
    }

    /// Read an unsigned integer of one to eight bytes.
    pub fn uint(&mut self, width: usize) -> Parse<u64> {
        if width == 0 || width > 8 {
            return Err(Stop::invalid("unsupported integer width"));
        }
        let raw = self.take(width)?;
        let fold = |value: u64, byte: &u8| value << 8 | u64::from(*byte);
        Ok(if self.big {
            raw.iter().fold(0, fold)
        } else {
            raw.iter().rev().fold(0, fold)
        })
    }

    pub fn u8(&mut self) -> Parse<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Parse<u16> {
        self.uint(2).map(|value| value as u16)
    }

    pub fn u32(&mut self) -> Parse<u32> {
        self.uint(4).map(|value| value as u32)
    }

    pub fn u64(&mut self) -> Parse<u64> {
        self.uint(8)
    }

    /// Read an unsigned integer and require it to fit an in-memory size.
    pub fn size(&mut self, width: usize) -> Parse<usize> {
        usize::try_from(self.uint(width)?).map_err(|_| Stop::invalid("size is out of range"))
    }

    pub fn c_string(&mut self) -> Parse<&'a [u8]> {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let end = find(rest, b"\0").ok_or_else(|| Stop::invalid("unterminated string"))?;
        self.pos += end + 1;
        Ok(&rest[..end])
    }
}

/// First position of a nonempty needle.
pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    let mut from = 0;
    while let Some(offset) = haystack.get(from..)?.iter().position(|byte| *byte == first) {
        let start = from + offset;
        if haystack[start + 1..].starts_with(rest) {
            return Some(start);
        }
        from = start + 1;
    }
    None
}

/// Decode a NUL-padded text field.
pub fn padded_text(raw: &[u8]) -> String {
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    sanitize(&String::from_utf8_lossy(&raw[..end]))
}
