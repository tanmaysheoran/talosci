use super::{Result, MAX_INPUT};

pub(super) const MAX_DEPTH: usize = 32;
pub(super) const MAX_CHUNKS: usize = 500_000;
const MAX_INFO: usize = 128;

#[derive(Clone, Copy)]
pub(super) struct Chunk<'a> {
    pub tag: [u8; 4],
    pub body: &'a [u8],
}

impl<'a> Chunk<'a> {
    pub fn is_group(&self) -> bool {
        matches!(
            &self.tag,
            b"FOR4" | b"FOR8" | b"LIS4" | b"LIS8" | b"CAT4" | b"CAT8" | b"LIST" | b"CAT "
        )
    }

    pub fn group(&self) -> Option<([u8; 4], &'a [u8], bool)> {
        let kind = self.body.get(..4)?;
        let wide = matches!(&self.tag, b"FOR8" | b"LIS8" | b"CAT8");
        Some(([kind[0], kind[1], kind[2], kind[3]], &self.body[4..], wide))
    }
}

pub(super) struct HeaderInfo {
    pub version: Option<String>,
    pub units: &'static str,
    pub radians: bool,
    pub file_info: Vec<(String, String)>,
    pub script_count: usize,
}

impl Default for HeaderInfo {
    fn default() -> Self {
        Self {
            version: None,
            units: "cm",
            radians: false,
            file_info: Vec::new(),
            script_count: 0,
        }
    }
}

pub(super) enum AttrVal {
    Vec3([f64; 3]),
    Scalar(f64),
    Int(i64),
    Bool(bool),
}

impl AttrVal {
    pub fn vec3(&self) -> Option<[f64; 3]> {
        match *self {
            Self::Vec3(v) => Some(v),
            _ => None,
        }
    }

    pub fn scalar(&self) -> Option<f64> {
        match *self {
            Self::Scalar(v) => Some(v),
            Self::Int(v) => Some(v as f64),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i64> {
        match *self {
            Self::Int(v) => Some(v),
            Self::Scalar(v) if v.is_finite() && v.fract() == 0.0 && v.abs() <= 1e12 => {
                Some(v as i64)
            }
            Self::Bool(v) => Some(i64::from(v)),
            _ => None,
        }
    }

    pub fn flag(&self) -> Option<bool> {
        match *self {
            Self::Bool(v) => Some(v),
            Self::Int(v) => Some(v != 0),
            Self::Scalar(v) => Some(v != 0.0),
            _ => None,
        }
    }
}

pub(super) fn decode_attr<'a>(tag: &[u8; 4], body: &'a [u8]) -> Result<Option<(&'a str, AttrVal)>> {
    let Some(nul) = body.iter().position(|&b| b == 0) else {
        return Ok(None);
    };
    let Ok(name) = std::str::from_utf8(&body[..nul]) else {
        return Ok(None);
    };
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) {
        return Ok(None);
    }
    let rest = &body[nul + 1..];
    let len = rest.len();
    let finite3 = |v: [f64; 3], msg: &str| -> Result<AttrVal> {
        if v.iter().any(|x| !x.is_finite()) {
            return Err(msg.into());
        }
        Ok(AttrVal::Vec3(v))
    };
    let val = match tag {
        b"DBL3" if (24..=26).contains(&len) => {
            let d = &rest[len - 24..];
            finite3(
                [
                    read_f64_be(&d[0..8]),
                    read_f64_be(&d[8..16]),
                    read_f64_be(&d[16..24]),
                ],
                "non-finite Maya DBL3 attribute",
            )?
        }
        b"FLT3" if (12..=14).contains(&len) => {
            let d = &rest[len - 12..];
            finite3(
                [
                    f64::from(read_f32_be(&d[0..4])),
                    f64::from(read_f32_be(&d[4..8])),
                    f64::from(read_f32_be(&d[8..12])),
                ],
                "non-finite Maya FLT3 attribute",
            )?
        }
        b"DBLE" if (8..=10).contains(&len) => {
            let v = read_f64_be(&rest[len - 8..]);
            if !v.is_finite() {
                return Err("non-finite Maya DBLE attribute".into());
            }
            AttrVal::Scalar(v)
        }
        b"FLOT" if (4..=6).contains(&len) => {
            let v = f64::from(read_f32_be(&rest[len - 4..]));
            if !v.is_finite() {
                return Err("non-finite Maya FLOT attribute".into());
            }
            AttrVal::Scalar(v)
        }
        b"LONG" if (4..=6).contains(&len) => AttrVal::Int(i64::from(read_i32_be(&rest[len - 4..]))),
        b"SHRT" if (2..=4).contains(&len) => AttrVal::Int(i64::from(read_i16_be(&rest[len - 2..]))),
        b"BOOL" | b"FLGS" if (1..=3).contains(&len) => AttrVal::Bool(rest[len - 1] != 0),
        _ => return Ok(None),
    };
    Ok(Some((name, val)))
}

pub(super) fn length_unit(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "millimeter" | "mm" => Some("mm"),
        "centimeter" | "cm" => Some("cm"),
        "meter" | "m" => Some("m"),
        "kilometer" | "km" => Some("km"),
        "inch" | "in" => Some("in"),
        "foot" | "ft" => Some("ft"),
        "yard" | "yd" => Some("yd"),
        "mile" | "mi" => Some("mi"),
        _ => None,
    }
}

pub(super) fn cm_in_unit(unit: &str) -> f64 {
    match unit {
        "mm" => 10.0,
        "m" => 0.01,
        "km" => 0.000_01,
        "in" => 1.0 / 2.54,
        "ft" => 1.0 / 30.48,
        "yd" => 1.0 / 91.44,
        "mi" => 1.0 / 160_934.4,
        _ => 1.0,
    }
}

pub(super) fn read_i16_be(b: &[u8]) -> i16 {
    i16::from_be_bytes([b[0], b[1]])
}
pub(super) fn read_u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
pub(super) fn read_i32_be(b: &[u8]) -> i32 {
    i32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
pub(super) fn read_u64_be(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
pub(super) fn read_f32_be(b: &[u8]) -> f32 {
    f32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
pub(super) fn read_f64_be(b: &[u8]) -> f64 {
    f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

pub(super) fn sanitize_text(raw: &[u8], max_chars: usize) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let text = String::from_utf8_lossy(&raw[..end]);
    let mut out = String::new();
    for ch in text.trim().chars().filter(|c| !c.is_control()) {
        if out.chars().count() >= max_chars {
            break;
        }
        out.push(ch);
    }
    out.trim().to_string()
}

fn valid_tag(raw: &[u8]) -> bool {
    raw.len() == 4
        && raw
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'#'))
}

pub(super) fn parse_chunks<'a>(
    bytes: &'a [u8],
    wide: bool,
    seen: &mut usize,
) -> Result<Vec<Chunk<'a>>> {
    let (unit, hdr) = if wide {
        (8usize, 16usize)
    } else {
        (4usize, 8usize)
    };
    let (mut found, mut at) = (Vec::new(), 0usize);
    while at < bytes.len() {
        if !valid_tag(&bytes[at..bytes.len().min(at + 4)]) {
            let pad = at
                .checked_next_multiple_of(unit)
                .unwrap_or(bytes.len())
                .max(at.saturating_add(4))
                .min(bytes.len());
            if bytes[at..pad].iter().all(|&b| b == 0) && pad - at <= unit {
                at = pad;
                continue;
            }
            return Err("a Maya binary chunk header is damaged".into());
        }
        if *seen >= MAX_CHUNKS {
            return Err("the Maya binary file exceeds the chunk limit".into());
        }
        let end_hdr = at
            .checked_add(hdr)
            .filter(|&e| e <= bytes.len())
            .ok_or("truncated Maya binary chunk header")?;
        let tag = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        let size = if wide {
            if bytes[at + 4..at + 8] != [0, 0, 0, 0] {
                return Err("non-zero reserved bytes in Maya FOR8 chunk header".into());
            }
            usize::try_from(read_u64_be(&bytes[at + 8..at + 16]))
                .map_err(|_| "Maya FOR8 chunk length overflows platform size")?
        } else {
            read_u32_be(&bytes[at + 4..at + 8]) as usize
        };
        let end_body = end_hdr
            .checked_add(size)
            .filter(|&e| e <= bytes.len())
            .ok_or("truncated Maya binary chunk body")?;
        found.push(Chunk {
            tag,
            body: &bytes[end_hdr..end_body],
        });
        *seen += 1;
        at = end_body;
        let aligned = at
            .checked_next_multiple_of(unit)
            .unwrap_or(bytes.len())
            .min(bytes.len());
        if bytes[at..aligned].iter().all(|&b| b == 0) {
            at = aligned;
        }
    }
    Ok(found)
}

pub(super) fn parse_root(bytes: &[u8]) -> Result<(&[u8], bool)> {
    if bytes.len() > MAX_INPUT {
        return Err("Maya source exceeds scene byte budget".into());
    }
    let wide = match bytes.get(..4) {
        Some(b"FOR4") => false,
        Some(b"FOR8") => true,
        _ => return Err("the Maya binary FOR4/FOR8 header is missing".into()),
    };
    let mut seen = 0usize;
    let outer = parse_chunks(bytes, wide, &mut seen)?;
    let Some((kind, body, gwide)) = outer.first().and_then(Chunk::group) else {
        return Err("the Maya binary root group or form type is missing".into());
    };
    if &kind != b"Maya" {
        return Err("the Maya binary root form type is not Maya".into());
    }
    Ok((body, gwide))
}

pub(super) fn parse_header(
    body: &[u8],
    wide: bool,
    seen: &mut usize,
    header: &mut HeaderInfo,
) -> Result<()> {
    for chunk in parse_chunks(body, wide, seen)? {
        match &chunk.tag {
            b"VERS" => {
                let text = sanitize_text(chunk.body, 512);
                if !text.is_empty() {
                    header.version = Some(text);
                }
            }
            b"LUNI" => {
                if let Some(unit) = length_unit(&sanitize_text(chunk.body, 64)) {
                    header.units = unit;
                }
            }
            b"AUNI" => {
                let text = sanitize_text(chunk.body, 64).to_ascii_lowercase();
                header.radians = matches!(text.as_str(), "rad" | "radian" | "radians");
            }
            b"FINF" => {
                let mut parts = chunk.body.split(|&b| b == 0);
                let key = parts
                    .next()
                    .map(|s| sanitize_text(s, 256))
                    .unwrap_or_default();
                let val = parts
                    .next()
                    .map(|s| sanitize_text(s, 1024))
                    .unwrap_or_default();
                if !key.is_empty() && header.file_info.len() < MAX_INFO {
                    header.file_info.push((key, val));
                }
            }
            _ => {}
        }
    }
    Ok(())
}
