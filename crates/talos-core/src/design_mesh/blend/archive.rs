use super::super::{Result, MAX_VERTICES};
use super::dna::{Dna, Encoding, Reader};
pub(super) use super::record::Record;
use std::collections::HashMap;

const MAX_BLOCKS: usize = 500_000;
const MAX_RAW_ITEMS: usize = 3 * MAX_VERTICES;
const INDEXED: &[[u8; 4]] = &[
    *b"OB\0\0", *b"ME\0\0", *b"MA\0\0", *b"NT\0\0", *b"DATA", *b"ID\0\0",
];

#[derive(Clone, Copy)]
pub(super) struct Block<'a> {
    pub code: [u8; 4],
    pub address: u64,
    index: usize,
    count: usize,
    pub(super) bytes: &'a [u8],
}

pub(super) struct Archive<'a> {
    pub version: u32,
    pub blocks: Vec<Block<'a>>,
    addresses: HashMap<u64, Block<'a>>,
    pub(super) encoding: Encoding,
    pub(super) dna: Dna<'a>,
}

fn parse_digits(raw: Option<&[u8]>) -> Option<u32> {
    let raw = raw?;
    raw.iter()
        .all(u8::is_ascii_digit)
        .then(|| std::str::from_utf8(raw).ok()?.parse().ok())
        .flatten()
}

fn parse_header(bytes: &[u8]) -> Result<(usize, u32, Encoding, bool)> {
    if !bytes.starts_with(b"BLENDER") {
        return Err("the Blender file header is missing".into());
    }
    let byte_order = |byte| match byte {
        Some(b'v') => Ok(false),
        Some(b'V') => Ok(true),
        _ => Err("invalid Blender byte order"),
    };
    if let Some(pointer) = match bytes.get(7) {
        Some(b'_') => Some(4),
        Some(b'-') => Some(8),
        _ => None,
    } {
        let encoding = Encoding {
            pointer,
            big: byte_order(bytes.get(8).copied())?,
        };
        let version =
            parse_digits(bytes.get(9..12)).ok_or("Blender file version is missing or invalid")?;
        if !(248..=499).contains(&version) {
            return Err(format!(
                "unsupported Blender {version} mesh layout; supported releases are 2.48–5.99"
            ));
        }
        return Ok((12, version, encoding, false));
    }
    let size =
        parse_digits(bytes.get(7..9)).ok_or("unsupported Blender pointer or header layout")?;
    let layout =
        parse_digits(bytes.get(10..12)).ok_or("unsupported Blender pointer or header layout")?;
    if size != 17 || bytes.get(9) != Some(&b'-') || layout != 1 {
        return Err("unsupported Blender pointer or header layout".into());
    }
    let encoding = Encoding {
        pointer: 8,
        big: byte_order(bytes.get(12).copied())?,
    };
    let version =
        parse_digits(bytes.get(13..17)).ok_or("Blender file version is missing or invalid")?;
    if !(500..=599).contains(&version) {
        return Err(format!(
            "unsupported Blender {version} mesh layout; supported releases are 2.48–5.99"
        ));
    }
    Ok((17, version, encoding, true))
}

impl<'a> Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let (offset, version, encoding, wide_blocks) = parse_header(bytes)?;
        let mut input = Reader {
            remaining: &bytes[offset..],
            encoding,
        };
        let mut blocks = Vec::new();
        let mut dna = None;
        loop {
            if blocks.len() >= MAX_BLOCKS {
                return Err("Blender block count exceeds the scene limit".into());
            }
            let code: [u8; 4] = input.take(4)?.try_into().expect("four bytes");
            let (length, address, index, count) = if wide_blocks {
                let index = input.number(4)?;
                let address = encoding.uint(input.take(8)?)?;
                let length = input.number(8)?;
                let count = input.number(8)?;
                (length, address, index, count)
            } else {
                let length = input.number(4)?;
                let address = encoding.uint(input.take(encoding.pointer)?)?;
                let index = input.number(4)?;
                let count = input.number(4)?;
                (length, address, index, count)
            };
            let body = input.take(length)?;
            if &code == b"ENDB" {
                if length != 0
                    || address != 0
                    || index != 0
                    || count != 0
                    || !input.remaining.is_empty()
                {
                    return Err("invalid Blender end block".into());
                }
                break;
            }
            if &code == b"DNA1" {
                if index != 0 || count != 1 || dna.is_some() {
                    return Err("invalid or duplicate Blender DNA1 block".into());
                }
                dna = Some(Dna::parse(body, encoding)?);
            }
            blocks.push(Block {
                code,
                address,
                index,
                count,
                bytes: body,
            });
        }
        let dna = dna.ok_or("the Blender SDNA catalog is missing")?;
        let mut addresses = HashMap::new();
        for block in &blocks {
            if block.index >= dna.count {
                return Err("invalid Blender block structure index".into());
            }
            if INDEXED.contains(&block.code)
                && (block.address == 0 || addresses.insert(block.address, *block).is_some())
            {
                return Err("missing or duplicate Blender data address".into());
            }
        }
        Ok(Self {
            version,
            blocks,
            addresses,
            encoding,
            dna,
        })
    }

    pub fn record<'s>(&'s self, block: Block<'a>, owner: &'static str) -> Result<Record<'s, 'a>> {
        self.typed(block, owner, 1)?
            .next()
            .ok_or_else(|| format!("missing Blender {owner} record"))
    }

    pub fn record_at<'s>(&'s self, address: u64, owner: &'static str) -> Result<Record<'s, 'a>> {
        let block = self
            .addresses
            .get(&address)
            .copied()
            .filter(|block| matches!(&block.code, b"DATA" | b"NT\0\0"))
            .ok_or_else(|| format!("unresolved Blender {owner} address"))?;
        let structure = self.dna.structure(owner)?;
        if block.index != structure.index
            || block.count == 0
            || structure.length == 0
            || structure.length.checked_mul(block.count) != Some(block.bytes.len())
        {
            return Err(format!("invalid Blender {owner} block shape or count"));
        }
        Ok(Record::new(
            self,
            structure.name,
            &block.bytes[..structure.length],
        ))
    }

    pub fn resolve(&self, address: u64, code: &[u8; 4]) -> Result<Block<'a>> {
        self.addresses
            .get(&address)
            .copied()
            .filter(|block| &block.code == code)
            .ok_or_else(|| {
                format!(
                    "unresolved or mismatched Blender {} address",
                    String::from_utf8_lossy(code)
                )
            })
    }

    pub fn is_linked(&self, address: u64) -> bool {
        self.addresses
            .get(&address)
            .is_some_and(|block| &block.code == b"ID\0\0")
    }

    pub fn raw_data(&self, address: u64, length: usize) -> Result<&'a [u8]> {
        let block = self.resolve(address, b"DATA")?;
        if block.index != 0
            || (block.count != 1 && block.count != length)
            || block.bytes.len() < length
            || block.bytes.len() > length.next_multiple_of(4)
        {
            return Err("invalid Blender raw data block shape".into());
        }
        Ok(&block.bytes[..length])
    }

    pub fn raw_floats(&self, address: u64, count: usize) -> Result<Vec<f32>> {
        let raw = self.raw_words(address, count)?;
        raw.chunks_exact(4)
            .map(|chunk| {
                let value = f32::from_bits(self.encoding.uint(chunk)? as u32);
                if value.is_finite() {
                    Ok(value)
                } else {
                    Err("non-finite Blender floating-point data".into())
                }
            })
            .collect()
    }

    pub fn raw_i32s(&self, address: u64, count: usize) -> Result<Vec<i32>> {
        let raw = self.raw_words(address, count)?;
        raw.chunks_exact(4)
            .map(|chunk| Ok(self.encoding.uint(chunk)? as u32 as i32))
            .collect()
    }

    fn raw_words(&self, address: u64, count: usize) -> Result<&'a [u8]> {
        if count > MAX_RAW_ITEMS {
            return Err("Blender raw array exceeds the scene limit".into());
        }
        let byte_len = count
            .checked_mul(4)
            .ok_or("Blender raw array size overflows")?;
        let block = self.resolve(address, b"DATA")?;
        if block.bytes.len() < byte_len {
            return Err("truncated Blender raw array block".into());
        }
        Ok(&block.bytes[..byte_len])
    }

    pub fn pointer_array(&self, address: u64, count: usize) -> Result<Vec<u64>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let byte_len = count
            .checked_mul(self.encoding.pointer)
            .ok_or("Blender pointer array size overflows")?;
        let block = self.resolve(address, b"DATA")?;
        if block.index != 0
            || (block.count != 1 && block.count != count)
            || block.bytes.len() < byte_len
            || block.bytes.len() > byte_len.next_multiple_of(4)
        {
            return Err("invalid Blender pointer array block shape".into());
        }
        block.bytes[..byte_len]
            .chunks_exact(self.encoding.pointer)
            .map(|raw| self.encoding.uint(raw))
            .collect()
    }

    pub fn array<'s>(
        &'s self,
        address: u64,
        owner: &'static str,
        count: usize,
    ) -> Result<impl Iterator<Item = Record<'s, 'a>> + 's> {
        self.typed(self.resolve(address, b"DATA")?, owner, count)
    }

    fn typed<'s>(
        &'s self,
        block: Block<'a>,
        owner: &'static str,
        count: usize,
    ) -> Result<impl Iterator<Item = Record<'s, 'a>> + 's> {
        let structure = self.dna.structure(owner)?;
        if block.index != structure.index
            || block.count != count
            || structure.length.checked_mul(count) != Some(block.bytes.len())
            || structure.length == 0
        {
            return Err(format!("invalid Blender {owner} block shape or count"));
        }
        Ok(block
            .bytes
            .chunks_exact(structure.length)
            .map(move |bytes| Record::new(self, structure.name, bytes)))
    }
}
