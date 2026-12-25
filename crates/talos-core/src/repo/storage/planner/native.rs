use std::collections::HashSet;

use super::regions::Regions;

const MAX_RECORDS: usize = 262_144;
const MAX_DNA_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn is_blender(bytes: &[u8]) -> bool {
    bytes.starts_with(b"BLENDER")
}

pub(super) fn blender(bytes: &[u8]) -> Option<Regions> {
    let [pointer, order, version @ ..] = bytes.get(7..12)? else {
        return None;
    };
    let width = match pointer {
        b'_' => 4,
        b'-' => 8,
        _ => return None,
    };
    let wire = match order {
        b'v' => u32::from_le_bytes,
        b'V' => u32::from_be_bytes,
        _ => return None,
    };
    if !version.iter().all(u8::is_ascii_digit) || version == b"000" {
        return None;
    }
    let mut at = 12;
    let mut regions = Regions::default();
    let mut dna = false;
    let mut typed = Vec::new();
    while regions.payloads.len() < MAX_RECORDS {
        let end = at + 16 + width;
        let header = bytes.get(at..end)?;
        let code = header.get(..4)?;
        let length = wire(header.get(4..8)?.try_into().ok()?) as usize;
        let next = end.checked_add(length)?;
        if code == b"ENDB" {
            return (dna
                && length == 0
                && next == bytes.len()
                && header[8..].iter().all(|&byte| byte == 0))
            .then_some(regions);
        }
        if dna || !blender_tag(code) {
            return None;
        }
        let payload = bytes.get(end..next)?;
        let structure = wire(header.get(8 + width..12 + width)?.try_into().ok()?) as usize;
        let count = wire(header.get(12 + width..16 + width)?.try_into().ok()?) as usize;
        if code == b"DNA1" {
            let sizes = catalog(payload, wire, *order == b'V')?;
            if structure != 0
                || typed.iter().any(|&(index, count, length)| {
                    sizes
                        .get(index)
                        .and_then(|size: &usize| size.checked_mul(count))
                        != Some(length)
                })
            {
                return None;
            }
            dna = true;
        } else if structure != 0 {
            typed.push((structure, count, length));
        }
        regions.payloads.push(end..next);
        at = next;
    }
    None
}

fn blender_tag(code: &[u8]) -> bool {
    tag(code) || (tag(&code[..2]) && code[2..] == [0, 0])
}

fn catalog(mut raw: &[u8], wire: fn([u8; 4]) -> u32, big: bool) -> Option<Vec<usize>> {
    if raw.len() > MAX_DNA_BYTES {
        return None;
    }
    raw = raw.strip_prefix(b"SDNANAME")?;
    let count = take_u32(&mut raw, wire)?;
    dna_strings(&mut raw, count)?;
    raw = raw.strip_prefix(b"TYPE")?;
    let types = take_u32(&mut raw, wire)?;
    dna_strings(&mut raw, types)?;
    raw = raw.strip_prefix(b"TLEN")?;
    let sizes = raw.get(..types.checked_mul(2)?)?;
    raw = raw.get(sizes.len().next_multiple_of(4)..)?;
    raw = raw.strip_prefix(b"STRC")?;
    let structures = take_u32(&mut raw, wire)?;
    if structures == 0 || structures > types {
        return None;
    }
    let read = |at: &[u8]| -> Option<usize> {
        let pair = at.get(..2)?.try_into().ok()?;
        Some(usize::from(if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }))
    };
    let mut seen = HashSet::new();
    let mut structs = Vec::new();
    for _ in 0..structures {
        let kind = read(raw)?;
        let count_fields = read(raw.get(2..)?)?;
        if kind >= types || !seen.insert(kind) {
            return None;
        }
        structs.push(read(&sizes[kind * 2..])?);
        for field in raw.get(4..4 + count_fields * 4)?.chunks_exact(4) {
            if read(field)? >= types || read(&field[2..])? >= count {
                return None;
            }
        }
        raw = &raw[4 + count_fields * 4..];
    }
    raw.is_empty().then_some(structs)
}

fn take_u32(raw: &mut &[u8], wire: fn([u8; 4]) -> u32) -> Option<usize> {
    let count = wire(raw.get(..4)?.try_into().ok()?) as usize;
    *raw = &raw[4..];
    Some(count)
}

fn dna_strings(raw: &mut &[u8], count: usize) -> Option<()> {
    if count == 0 || count > MAX_RECORDS {
        return None;
    }
    let mut strings = raw.splitn(count + 1, |byte| *byte == 0);
    for _ in 0..count {
        if strings.next()?.is_empty() {
            return None;
        }
    }
    let rest = strings.next()?;
    *raw = raw.get((raw.len() - rest.len()).next_multiple_of(4)..)?;
    Some(())
}

fn tag(code: &[u8]) -> bool {
    code.iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'#'))
        && code.iter().any(u8::is_ascii_alphabetic)
}

fn group(code: &[u8]) -> Option<usize> {
    match code {
        b"FORM" | b"LIST" | b"CAT " => Some(2),
        b"FOR4" | b"LIS4" | b"CAT4" => Some(4),
        b"FOR8" | b"LIS8" | b"CAT8" => Some(8),
        _ => None,
    }
}

pub(super) fn is_maya(bytes: &[u8]) -> bool {
    let code = bytes.get(..4);
    let at = match code {
        Some(b"FORM" | b"FOR4") => 8,
        Some(b"FOR8") => 16,
        _ => return false,
    };
    bytes.get(at..at + 4) == Some(b"Maya")
}

pub(super) fn maya(bytes: &[u8]) -> Option<Regions> {
    let mut scan = Maya {
        regions: Regions::default(),
        remaining: MAX_RECORDS,
        header: false,
    };
    let width = group(bytes.get(..4)?)?;
    if !is_maya(bytes) {
        return None;
    }
    let body = iff_body(bytes, 0, width, bytes.len())?;
    if aligned(bytes, body.end, width, bytes.len())? != bytes.len() {
        return None;
    }
    scan.walk(bytes, body.start + 4, body.end, width, 1, false)?;
    scan.header.then_some(scan.regions)
}

struct Maya {
    regions: Regions,
    remaining: usize,
    header: bool,
}

impl Maya {
    fn walk(
        &mut self,
        bytes: &[u8],
        mut at: usize,
        end: usize,
        width: usize,
        depth: usize,
        header: bool,
    ) -> Option<()> {
        if depth > 32 {
            return None;
        }
        while at < end {
            self.remaining = self.remaining.checked_sub(1)?;
            let code = bytes.get(at..at + 4)?;
            if !tag(code) {
                return None;
            }
            let body = iff_body(bytes, at, width, end)?;
            at = aligned(bytes, body.end, width, end)?;
            if let Some(child_width) = group(code) {
                let kind = bytes.get(body.start..body.start + 4)?;
                if body.len() < 4 || !tag(kind) {
                    return None;
                }
                self.walk(
                    bytes,
                    body.start + 4,
                    body.end,
                    child_width,
                    depth + 1,
                    depth == 1 && kind == b"HEAD",
                )?;
            } else {
                if header && code == b"VERS" {
                    let version = bytes.get(body.clone())?.trim_ascii();
                    self.header |= version.first().is_some_and(u8::is_ascii_digit);
                }
                self.regions.payloads.push(body);
            }
        }
        Some(())
    }
}

fn iff_body(bytes: &[u8], at: usize, width: usize, end: usize) -> Option<std::ops::Range<usize>> {
    let head = if width == 8 { 16 } else { 8 };
    let header = bytes.get(at..at + head)?;
    let size = if width == 8 {
        usize::try_from(u64::from_be_bytes(header[8..16].try_into().ok()?)).ok()?
    } else {
        u32::from_be_bytes(header[4..8].try_into().ok()?) as usize
    };
    let start = at + head;
    let stop = start.checked_add(size)?;
    (stop <= end).then_some(start..stop)
}

fn aligned(bytes: &[u8], at: usize, width: usize, end: usize) -> Option<usize> {
    for offset in at..=(at + width - 1).min(end) {
        if offset == end
            || (offset % width.min(4) == 0
                && offset + 4 <= end
                && bytes.get(offset..offset + 4).is_some_and(tag))
        {
            return Some(offset);
        }
        if bytes[offset] != 0 {
            break;
        }
    }
    None
}
