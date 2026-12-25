use crate::formats::input::{Bytes, Stop};

const MAX_ENTITIES: usize = 100_000;
const MAX_TOKENS: usize = 2_000_000;
const MAX_STRING_LEN: usize = 1 << 20;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(super) enum Token {
    Char(u8),
    I16(i16),
    I32(i32),
    F32(f32),
    F64(f64),
    Str(String),
    Bool(bool),
    Ref(Option<usize>),
    OpenBrace,
    CloseBrace,
    Position([f64; 3]),
    Vector([f64; 3]),
    EnumInt(i32),
    EnumStr(String),
    Ident(String),
    Subident(String),
    U32(u32),
    I64(i64),
}

impl Token {
    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Token::Str(s) | Token::EnumStr(s) | Token::Ident(s) | Token::Subident(s) => Some(s),
            _ => None,
        }
    }

    pub(super) fn as_f64(&self) -> Option<f64> {
        match *self {
            Token::F64(v) => Some(v),
            Token::F32(v) => Some(f64::from(v)),
            _ => None,
        }
    }

    pub(super) fn as_vec3(&self) -> Option<[f64; 3]> {
        match *self {
            Token::Position(v) | Token::Vector(v) => Some(v),
            _ => None,
        }
    }
}

pub(super) struct Record {
    pub(super) kind: String,
    pub(super) head: String,
    pub(super) tokens: Vec<Token>,
}

impl Record {
    pub(super) fn refs(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        self.tokens.iter().filter_map(|t| match t {
            Token::Ref(r) => Some(*r),
            _ => None,
        })
    }

    pub(super) fn ref_at(&self, index: usize) -> Option<usize> {
        self.refs().nth(index).flatten()
    }

    pub(super) fn vec3s(&self) -> Result<Vec<[f64; 3]>, String> {
        let mut out = Vec::new();
        for tok in &self.tokens {
            if let Some(v) = tok.as_vec3() {
                if v.iter().any(|c| !c.is_finite()) {
                    return Err("non-finite SAB vector".into());
                }
                out.push(v);
            }
        }
        Ok(out)
    }

    pub(super) fn finite_floats(&self) -> Result<Vec<f64>, String> {
        let mut out = Vec::new();
        for tok in &self.tokens {
            if let Some(v) = tok.as_f64() {
                if !v.is_finite() {
                    return Err("non-finite SAB float".into());
                }
                out.push(v);
            }
        }
        Ok(out)
    }

    pub(super) fn sense_reversed(&self) -> bool {
        for token in &self.tokens {
            match token {
                Token::EnumStr(s) | Token::Str(s) | Token::Ident(s) => {
                    if s.eq_ignore_ascii_case("reversed") {
                        return true;
                    }
                    if s.eq_ignore_ascii_case("forward") {
                        return false;
                    }
                }
                Token::EnumInt(v) => return *v != 0,
                Token::Bool(b) => return !*b,
                _ => {}
            }
        }
        false
    }
}

pub(super) struct SabFile {
    pub(super) kernel: Option<String>,
    pub(super) unit_name: Option<&'static str>,
    pub(super) records: Vec<Record>,
}

pub(super) fn has_sab_magic(bytes: &[u8]) -> bool {
    detect_header(bytes).is_some()
}

fn detect_header(bytes: &[u8]) -> Option<usize> {
    if bytes.starts_with(b"ASM BinaryFile4") || bytes.starts_with(b"ACIS BinaryFile") {
        Some(4)
    } else if bytes.starts_with(b"ASM BinaryFile8") {
        Some(8)
    } else {
        None
    }
}

fn err(stop: Stop) -> String {
    match stop {
        Stop::Limit(m) | Stop::Invalid(m) | Stop::Unsupported(m) => m,
    }
}

pub(super) fn tokenize(bytes: &[u8]) -> Result<SabFile, String> {
    let width = detect_header(bytes).ok_or("unrecognized SAB binary header")?;
    let mut input = Bytes::little(bytes).at(15);
    let _version = header_int(&mut input, width)?;
    let num_records = header_int(&mut input, width)?;
    let num_entities = header_int(&mut input, width)?;
    let _flags = header_int(&mut input, width)?;
    if num_records < 0
        || num_entities < 0
        || !matches!(usize::try_from(num_entities), Ok(n) if n <= MAX_ENTITIES)
    {
        return Err("SAB header entity count out of bounds".into());
    }
    let header_strings = read_header_strings(&mut input, bytes, width)?;
    if let Some(early) = header_strings.1 {
        return Ok(SabFile {
            kernel: early,
            unit_name: None,
            records: Vec::new(),
        });
    }
    let mut header_floats = Vec::new();
    while header_floats.len() < 8 && bytes.get(input.position()) == Some(&0x06) {
        if let Token::F64(v) = next_token(&mut input, width)? {
            header_floats.push(v);
        }
    }
    if bytes.get(input.position()) == Some(&0x0f) {
        input.skip(1).map_err(err)?;
    }
    let kernel = header_strings.0.get(1).cloned().filter(|s| !s.is_empty());
    let unit_name = header_floats.first().copied().and_then(unit_from_scale);
    let records = read_records(&mut input, bytes, width)?;
    Ok(SabFile {
        kernel,
        unit_name,
        records,
    })
}

fn read_header_strings(
    input: &mut Bytes,
    bytes: &[u8],
    width: usize,
) -> Result<(Vec<String>, Option<Option<String>>), String> {
    let mut strings: Vec<String> = Vec::new();
    while strings.len() < 16 {
        let Some(&tag) = bytes.get(input.position()) else {
            return Err("truncated SAB header".into());
        };
        if !matches!(tag, 0x07..=0x09) {
            break;
        }
        let tok = next_token(input, width)?;
        if is_end_marker(&tok) {
            let kernel = strings.get(1).cloned().filter(|s| !s.is_empty());
            return Ok((strings, Some(kernel)));
        }
        if let Token::Str(s) = tok {
            strings.push(s);
        }
    }
    Ok((strings, None))
}

fn read_records(input: &mut Bytes, bytes: &[u8], width: usize) -> Result<Vec<Record>, String> {
    let mut records = Vec::new();
    let mut total_tokens = 0usize;
    loop {
        if input.remaining() == 0 {
            return Err("truncated SAB stream before end marker".into());
        }
        let (mut tokens, mut ended, mut closed) = (Vec::new(), false, false);
        while let Some(&tag) = bytes.get(input.position()) {
            if tag == 0x0f {
                input.skip(1).map_err(err)?;
                closed = true;
                break;
            }
            let tok = next_token(input, width)?;
            total_tokens += 1;
            if total_tokens > MAX_TOKENS {
                return Err("SAB token limit exceeded".into());
            }
            if tokens.is_empty() && is_end_marker(&tok) {
                ended = true;
                break;
            }
            tokens.push(tok);
        }
        if ended {
            break;
        }
        if !closed {
            return Err("truncated SAB entity record".into());
        }
        if !tokens.is_empty() {
            if records.len() >= MAX_ENTITIES {
                return Err("SAB entity limit exceeded".into());
            }
            records.push(build_record(tokens));
        }
    }
    Ok(records)
}

fn header_int(input: &mut Bytes, width: usize) -> Result<i64, String> {
    if width == 8 {
        input.u64().map(|v| v as i64).map_err(err)
    } else {
        input.u32().map(|v| i64::from(v as i32)).map_err(err)
    }
}

fn read_len_str(input: &mut Bytes, width: usize) -> Result<String, String> {
    let len = input.size(width).map_err(err)?;
    if len > MAX_STRING_LEN {
        return Err("SAB string exceeds limit".into());
    }
    let raw = input.take(len).map_err(err)?;
    Ok(String::from_utf8_lossy(raw).into_owned())
}

fn read_vec3(input: &mut Bytes) -> Result<[f64; 3], String> {
    Ok([
        f64::from_bits(input.u64().map_err(err)?),
        f64::from_bits(input.u64().map_err(err)?),
        f64::from_bits(input.u64().map_err(err)?),
    ])
}

fn next_token(input: &mut Bytes, width: usize) -> Result<Token, String> {
    let tag = input.u8().map_err(err)?;
    Ok(match tag {
        0x02 => Token::Char(input.u8().map_err(err)?),
        0x03 => Token::I16(input.u16().map_err(err)? as i16),
        0x04 => Token::I32(input.u32().map_err(err)? as i32),
        0x05 => Token::F32(f32::from_bits(input.u32().map_err(err)?)),
        0x06 => Token::F64(f64::from_bits(input.u64().map_err(err)?)),
        0x07 => Token::Str(read_len_str(input, 1)?),
        0x08 => Token::Str(read_len_str(input, 2)?),
        0x09 => Token::Str(read_len_str(input, 4)?),
        0x0a => Token::Bool(true),
        0x0b => Token::Bool(false),
        0x0c => match header_int(input, width)? {
            raw if raw < 0 => Token::Ref(None),
            raw => Token::Ref(Some(
                usize::try_from(raw).map_err(|_| "SAB entity ref overflow")?,
            )),
        },
        0x0d => Token::OpenBrace,
        0x0e => Token::CloseBrace,
        0x10 => Token::Position(read_vec3(input)?),
        0x11 => Token::Vector(read_vec3(input)?),
        0x12 => Token::EnumInt(input.u32().map_err(err)? as i32),
        0x13 => Token::EnumStr(read_len_str(input, 1)?),
        0x14 => Token::Ident(read_len_str(input, 1)?),
        0x15 => Token::Subident(read_len_str(input, 1)?),
        0x16 => Token::U32(input.u32().map_err(err)?),
        0x17 => Token::I64(input.u64().map_err(err)? as i64),
        _ => return Err(format!("unknown SAB token tag 0x{tag:02x}")),
    })
}

fn build_record(tokens: Vec<Token>) -> Record {
    let names: Vec<&str> = tokens
        .iter()
        .map_while(|t| match t {
            Token::Ident(s) | Token::Subident(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    let head = names.first().copied().unwrap_or("").to_ascii_lowercase();
    let kind = if names.is_empty() {
        tokens
            .first()
            .and_then(Token::text)
            .unwrap_or("")
            .to_ascii_lowercase()
    } else {
        names.join("-").to_ascii_lowercase()
    };
    Record { kind, head, tokens }
}

fn is_end_marker(tok: &Token) -> bool {
    tok.text().is_some_and(|s| {
        s.eq_ignore_ascii_case("End-of-ACIS-data") || s.eq_ignore_ascii_case("End-of-ASM-data")
    })
}

fn unit_from_scale(scale: f64) -> Option<&'static str> {
    if !scale.is_finite() || scale <= 0.0 {
        None
    } else if (scale - 1.0).abs() < 1e-4 {
        Some("mm")
    } else if (scale - 10.0).abs() < 1e-3 {
        Some("cm")
    } else if (scale - 1000.0).abs() < 1e-1 {
        Some("m")
    } else if (scale - 25.4).abs() < 1e-3 {
        Some("in")
    } else {
        None
    }
}
