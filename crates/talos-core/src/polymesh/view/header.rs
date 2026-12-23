//! Strict OpenFOAM `FoamFile` header parsing and binary tokenizing for semantic mesh views.

use std::collections::BTreeSet;
use std::fs::File;
use std::ops::Range;
use std::path::Path;

use memmap2::Mmap;

use crate::polymesh::foam::{bad, Result};

/// Parsed and validated `FoamFile` header preserving architecture and metadata checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrictHeader {
    pub version: Option<String>,
    pub format: String,
    pub class: String,
    pub arch: Option<String>,
    pub location: Option<String>,
    pub object: String,
    pub note: Option<String>,
    pub has_supported_binary_arch: bool,
}

pub(crate) struct StrictTokens<'a> {
    full: &'a [u8],
    offset: usize,
}

impl<'a> StrictTokens<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self {
            full: bytes,
            offset: 0,
        }
    }

    fn rest(&self) -> &'a [u8] {
        &self.full[self.offset..]
    }

    fn skip_ws(&mut self) -> Result<()> {
        loop {
            while self.offset < self.full.len() && self.full[self.offset].is_ascii_whitespace() {
                self.offset += 1;
            }
            let rest = self.rest();
            if let Some(comment) = rest.strip_prefix(b"//") {
                let advance = comment
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(rest.len(), |pos| pos + 2);
                self.offset += advance;
            } else if let Some(comment) = rest.strip_prefix(b"/*") {
                let end = comment
                    .windows(2)
                    .position(|pair| pair == b"*/")
                    .ok_or_else(|| bad("unterminated block comment"))?;
                self.offset += end + 4;
            } else {
                return Ok(());
            }
        }
    }

    pub(crate) fn token(&mut self) -> Result<(&'a str, Range<usize>)> {
        self.skip_ws()?;
        let rest = self.rest();
        let Some(&first) = rest.first() else {
            return Err(bad("unexpected end of OpenFOAM file"));
        };
        if first == b'#' {
            return Err(bad("unsupported OpenFOAM directive in semantic mesh file"));
        }
        let start = self.offset;
        let (tok_start, tok_end, advance) = if b"{}();[]".contains(&first) {
            (start, start + 1, 1)
        } else if first == b'"' {
            let rel_end = rest[1..]
                .iter()
                .position(|&b| b == b'"')
                .ok_or_else(|| bad("unterminated quoted string"))?
                + 1;
            (start + 1, start + rel_end, rel_end + 1)
        } else {
            let rel_end = rest
                .iter()
                .position(|b| b.is_ascii_whitespace() || b"{}();[]".contains(b))
                .unwrap_or(rest.len());
            (start, start + rel_end, rel_end)
        };
        let text = std::str::from_utf8(&self.full[tok_start..tok_end])
            .map_err(|_| bad("non-UTF8 OpenFOAM header metadata"))?;
        self.offset += advance;
        Ok((text, start..self.offset))
    }

    pub(crate) fn expect(&mut self, expected: &str) -> Result<Range<usize>> {
        let (actual, span) = self.token()?;
        if actual == expected {
            Ok(span)
        } else {
            Err(bad(format!("expected {expected:?}, got {actual:?}")))
        }
    }

    pub(crate) fn count(&mut self) -> Result<usize> {
        let (text, _) = self.token()?;
        let n: usize = text
            .parse()
            .map_err(|_| bad(format!("invalid list count {text:?}")))?;
        if n > i32::MAX as usize {
            return Err(bad("list count exceeds signed 32-bit OpenFOAM label range"));
        }
        Ok(n)
    }

    pub(crate) fn open_list(&mut self) -> Result<usize> {
        let n = self.count()?;
        self.expect("(")?;
        Ok(n)
    }

    pub(crate) fn take_binary(&mut self, count: usize, width: usize) -> Result<Range<usize>> {
        let len = count
            .checked_mul(width)
            .ok_or_else(|| bad("binary payload length overflow"))?;
        let end = self
            .offset
            .checked_add(len)
            .ok_or_else(|| bad("binary payload offset overflow"))?;
        if end > self.full.len() {
            return Err(bad("truncated binary payload"));
        }
        let range = self.offset..end;
        self.offset = end;
        Ok(range)
    }

    pub(crate) fn expect_end(&mut self) -> Result<()> {
        self.skip_ws()?;
        if self.offset != self.full.len() {
            return Err(bad("unexpected trailing bytes in OpenFOAM file"));
        }
        Ok(())
    }
}

pub(crate) fn parse_strict_header(
    tokens: &mut StrictTokens<'_>,
    expected_object: &str,
    allowed_classes: &[&str],
) -> Result<StrictHeader> {
    tokens.expect("FoamFile")?;
    tokens.expect("{")?;
    let mut seen_keys = BTreeSet::new();
    let mut version = None;
    let mut format = None;
    let mut class = None;
    let mut arch = None;
    let mut location = None;
    let mut object = None;
    let mut note = None;
    loop {
        let (key, _) = tokens.token()?;
        if key == "}" {
            break;
        }
        if matches!(
            key,
            "version" | "format" | "class" | "arch" | "location" | "object" | "note"
        ) && !seen_keys.insert(key.to_string())
        {
            return Err(bad(format!("duplicate FoamFile key {key:?}")));
        }
        let (value, _) = tokens.token()?;
        tokens.expect(";")?;
        match key {
            "version" => version = Some(value.to_string()),
            "format" => format = Some(value.to_string()),
            "class" => class = Some(value.to_string()),
            "arch" => arch = Some(value.to_string()),
            "location" => location = Some(value.to_string()),
            "object" => object = Some(value.to_string()),
            "note" => note = Some(value.to_string()),
            _ => {}
        }
    }
    let format = format.ok_or_else(|| bad("missing FoamFile format"))?;
    let class = class.ok_or_else(|| bad("missing FoamFile class"))?;
    let object = object.ok_or_else(|| bad("missing FoamFile object"))?;
    if object != expected_object || !allowed_classes.contains(&class.as_str()) {
        return Err(bad(format!(
            "unsupported object/class {object}/{class} for {expected_object}"
        )));
    }
    let mut has_lsb = false;
    let mut has_label32 = false;
    let mut has_scalar64 = false;
    if let Some(arch_str) = &arch {
        for field in arch_str.split(';').map(str::trim).filter(|f| !f.is_empty()) {
            match field {
                "LSB" => has_lsb = true,
                "label=32" => has_label32 = true,
                "scalar=64" => has_scalar64 = true,
                other => return Err(bad(format!("unsupported OpenFOAM arch field {other:?}"))),
            }
        }
    }
    Ok(StrictHeader {
        version,
        format,
        class,
        arch,
        location,
        object,
        note,
        has_supported_binary_arch: has_lsb && has_label32 && has_scalar64,
    })
}

pub(crate) fn require_binary_header(
    tokens: &mut StrictTokens<'_>,
    expected_object: &str,
    allowed_classes: &[&str],
) -> Result<StrictHeader> {
    let header = parse_strict_header(tokens, expected_object, allowed_classes)?;
    if header.format != "binary" {
        return Err(bad(format!(
            "unsupported {expected_object} format {:?}",
            header.format
        )));
    }
    if !header.has_supported_binary_arch {
        return Err(bad(format!(
            "{expected_object} must explicitly declare arch \"LSB;label=32;scalar=64\""
        )));
    }
    Ok(header)
}

pub(crate) fn map_readonly(path: &Path) -> Result<Mmap> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err(bad(format!("{}: empty OpenFOAM file", path.display())));
    }
    unsafe { Mmap::map(&file) }.map_err(|err| bad(format!("{}: {err}", path.display())))
}
