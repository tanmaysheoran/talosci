use super::super::{Result, MAX_VERTICES};
use super::elements;
use super::materials::Materials;
use std::collections::{BTreeMap, BTreeSet};

const MAX_ELEMENTS: usize = 50_000;
const MAX_TYPES: usize = 1024;
const MAX_LINE: usize = 2048;

pub(super) struct Element {
    pub id: u32,
    pub material: u32,
    pub type_id: u32,
    pub node_ids: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Archive {
    pub nodes: BTreeMap<u32, [f64; 3]>,
    pub elements: Vec<Element>,
    pub types: BTreeMap<u32, u32>,
    pub materials: Materials,
    pub units: Option<&'static str>,
}

pub(super) fn id(text: &str) -> Result<u32> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid positive CDB identifier: {text:?}"))
}

pub(super) fn real(text: &str) -> Result<f64> {
    text.trim()
        .replace(['d', 'D'], "E")
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("invalid CDB real: {text:?}"))
}

fn width(token: &str, marker: char, count: usize) -> Result<usize> {
    let (n, w) = token
        .split_once(marker)
        .ok_or("unsupported CDB FORTRAN format")?;
    if n.parse::<usize>() != Ok(count) {
        return Err("unsupported CDB FORTRAN repeat count".into());
    }
    let w = if marker == 'e' {
        let (w, precision) = w
            .split_once('.')
            .ok_or("missing CDB FORTRAN real precision")?;
        let (digits, exponent) = precision.split_once('e').unwrap_or((precision, "1"));
        if digits.parse::<u8>().is_err() || exponent.parse::<u8>().is_err() {
            return Err("invalid CDB FORTRAN real precision".into());
        }
        w
    } else {
        w
    };
    w.parse::<usize>()
        .ok()
        .filter(|value| (1..=40).contains(value))
        .ok_or_else(|| "invalid CDB FORTRAN field width".into())
}

fn format(line: &str) -> Result<String> {
    if line.len() > 128 {
        return Err("CDB FORTRAN format exceeds the size limit".into());
    }
    let line: String = line.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    line.strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "missing CDB FORTRAN format".into())
}

fn fields(line: &str, width: usize) -> impl Iterator<Item = &str> {
    line.as_bytes().chunks(width).map(|chunk| {
        std::str::from_utf8(chunk)
            .expect("the archive is ASCII")
            .trim()
    })
}

fn node_end(line: &str) -> bool {
    if line.trim() == "-1" {
        return true;
    }
    let mut fields = line.split(',').map(str::trim);
    fields
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("N"))
        && fields.next().is_some_and(|rev| rev.starts_with(['R', 'r']))
        && fields
            .next()
            .is_some_and(|field| field.eq_ignore_ascii_case("LOC"))
        && fields.next() == Some("-1")
}

impl Archive {
    pub(super) fn parse(text: &str) -> Result<Self> {
        let mut archive = Self::default();
        let mut lines = text
            .lines()
            .map(|line| line.split('!').next().unwrap_or("").trim_end());
        while let Some(line) = lines.next() {
            if line.len() > MAX_LINE {
                return Err("CDB line exceeds the size limit".into());
            }
            let mut record = line.split(',').map(str::trim);
            let command = record.next().unwrap_or("").to_ascii_uppercase();
            match command.as_str() {
                "NBLOCK" | "EBLOCK" => {
                    let field_spec = record.next().unwrap_or("");
                    let block_fields = if command == "NBLOCK" {
                        match field_spec {
                            "3" => 3,
                            "6" => 6,
                            _ => return Err("unsupported non-SOLID CDB block".into()),
                        }
                    } else if field_spec == "19" {
                        19
                    } else {
                        return Err("unsupported non-SOLID CDB block".into());
                    };
                    let kind = record.next().unwrap_or("");
                    if !kind.is_empty() && !kind.eq_ignore_ascii_case("SOLID") {
                        return Err("unsupported non-SOLID CDB block".into());
                    }
                    let _max_id = record.next();
                    let count = record
                        .next()
                        .filter(|item| !item.is_empty())
                        .map(str::parse::<usize>)
                        .transpose()
                        .map_err(|_| "invalid CDB block count")?;
                    if command == "NBLOCK" {
                        archive.read_nodes(&mut lines, block_fields, count)?;
                    } else {
                        archive.read_elements(&mut lines, count)?;
                    }
                }
                "ET" => {
                    let local = id(record.next().ok_or("CDB ET has no local type ID")?)?;
                    let name = record
                        .next()
                        .ok_or("CDB ET has no element kind")?
                        .to_ascii_uppercase();
                    let number = elements::parse_et_kind(&name)?;
                    if archive.types.len() >= MAX_TYPES
                        || archive
                            .types
                            .insert(local, number)
                            .is_some_and(|old| old != number)
                    {
                        return Err(
                            "CDB element type table is too large or has conflicting definitions"
                                .into(),
                        );
                    }
                }
                "/UNITS" => {
                    archive.units = match record.next().unwrap_or("").to_ascii_uppercase().as_str()
                    {
                        "SI" | "MKS" => Some("m"),
                        "CGS" => Some("cm"),
                        "MPA" => Some("mm"),
                        "BFT" => Some("ft"),
                        "BIN" => Some("in"),
                        _ => None,
                    };
                }
                "MP" | "MPDATA" => archive
                    .materials
                    .define(&command, &record.collect::<Vec<_>>())?,
                _ => {}
            }
        }
        if archive.nodes.is_empty() || archive.elements.is_empty() {
            return Err("CDB NBLOCK and EBLOCK with static solid geometry are required".into());
        }
        let mut ids = BTreeSet::new();
        for element in &archive.elements {
            if !ids.insert(element.id) {
                return Err("duplicate CDB element ID".into());
            }
            if element
                .node_ids
                .iter()
                .any(|id| !archive.nodes.contains_key(id))
            {
                return Err(format!(
                    "CDB element {} references an absent node",
                    element.id
                ));
            }
        }
        archive.elements.sort_unstable_by_key(|element| element.id);
        Ok(archive)
    }

    fn read_nodes<'a>(
        &mut self,
        lines: &mut impl Iterator<Item = &'a str>,
        block_fields: usize,
        count: Option<usize>,
    ) -> Result<()> {
        let format = format(lines.next().ok_or("missing NBLOCK FORTRAN format")?)?;
        let (int_format, real_format) = format
            .split_once(',')
            .ok_or("invalid NBLOCK FORTRAN format")?;
        let iw = width(int_format, 'i', 3)?;
        let (real_count, rw) = if block_fields == 6 {
            width(real_format, 'e', 6)
                .map(|rw| (6, rw))
                .or_else(|_| width(real_format, 'e', 3).map(|rw| (3, rw)))?
        } else {
            (3, width(real_format, 'e', 3)?)
        };
        let start = self.nodes.len();
        for line in lines.by_ref() {
            if node_end(line) {
                return check_count(count, self.nodes.len() - start, "NBLOCK");
            }
            if self.nodes.len() >= MAX_VERTICES
                || line.len() < iw
                || line.len() > 3 * iw + real_count * rw
            {
                return Err("invalid or over-budget NBLOCK row".into());
            }
            let int_end = line.len().min(3 * iw);
            let (integers, reals) = line.split_at(int_end);
            let node = id(&integers[..iw])?;
            for attribute in fields(&integers[iw..], iw) {
                if !attribute.is_empty() {
                    attribute
                        .parse::<i32>()
                        .map_err(|_| "invalid NBLOCK integer attribute")?;
                }
            }
            let mut xyz = [0.0; 3];
            for (index, field) in fields(reals, rw).enumerate() {
                if !field.is_empty() {
                    let value = real(field)?;
                    if index < 3 {
                        xyz[index] = value;
                    }
                }
            }
            if self.nodes.insert(node, xyz).is_some() {
                return Err("duplicate CDB node ID".into());
            }
        }
        Err("unterminated NBLOCK".into())
    }

    fn read_elements<'a>(
        &mut self,
        lines: &mut impl Iterator<Item = &'a str>,
        count: Option<usize>,
    ) -> Result<()> {
        const RECORD_WIDTH: usize = 19;
        const HEADER: usize = 11;
        let format = format(lines.next().ok_or("missing EBLOCK FORTRAN format")?)?;
        let width = width(&format, 'i', RECORD_WIDTH)?;
        let start = self.elements.len();
        while let Some(line) = lines.next() {
            if line.trim() == "-1" {
                return check_count(count, self.elements.len() - start, "EBLOCK");
            }
            if self.elements.len() >= MAX_ELEMENTS {
                return Err("CDB element count exceeds the scene limit".into());
            }
            let row = element_row(line, width)?;
            if row.len() < HEADER {
                return Err("EBLOCK element header is truncated".into());
            }
            let n = row[8] as usize;
            if !(1..=64).contains(&n)
                || row.len() > HEADER + n
                || (row.len() < HEADER + n && row.len() != RECORD_WIDTH)
            {
                return Err("invalid EBLOCK element connectivity length".into());
            }
            let mut node_ids = row[HEADER..].to_vec();
            while node_ids.len() < n {
                let line = lines.next().ok_or("EBLOCK connectivity is truncated")?;
                let row = element_row(line, width)?;
                if row.len() != (n - node_ids.len()).min(RECORD_WIDTH) {
                    return Err("EBLOCK continuation has the wrong number of nodes".into());
                }
                node_ids.extend(row);
            }
            if row[0] == 0 || row[1] == 0 || row[10] == 0 || node_ids.contains(&0) {
                return Err("EBLOCK material, type, element and node IDs must be positive".into());
            }
            self.elements.push(Element {
                id: row[10],
                material: row[0],
                type_id: row[1],
                node_ids,
            });
        }
        Err("unterminated EBLOCK".into())
    }
}

fn check_count(expected: Option<usize>, actual: usize, block: &str) -> Result<()> {
    if expected.is_some_and(|count| count != actual) {
        return Err(format!("{block} record count disagrees with its header"));
    }
    Ok(())
}

fn element_row(line: &str, width: usize) -> Result<Vec<u32>> {
    if line.is_empty() || line.len() > width * 19 || line.len() % width != 0 {
        return Err("invalid EBLOCK fixed-width row".into());
    }
    fields(line, width)
        .map(|field| {
            field
                .parse::<u32>()
                .map_err(|_| "invalid EBLOCK integer".into())
        })
        .collect()
}
