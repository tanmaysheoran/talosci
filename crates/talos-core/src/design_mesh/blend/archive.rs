use super::super::Result;
use super::dna::{Dna, Encoding, Reader};
pub(super) use super::record::Record;
use std::collections::hash_map::{Entry, HashMap};

const MAX_BLOCKS: usize = 500_000;
const DATABLOCKS: &[[u8; 4]] = &[
    *b"OB\0\0", *b"ME\0\0", *b"MA\0\0", *b"NT\0\0", *b"SC\0\0", *b"ID\0\0",
];

#[derive(Clone, Copy)]
pub(super) struct Block<'a> {
    pub code: [u8; 4],
    pub address: u64,
    pub datablock: usize,
    pub index: usize,
    pub count: usize,
    pub bytes: &'a [u8],
}

impl Block<'_> {
    fn same_contents(&self, other: &Self) -> bool {
        self.index == other.index && self.count == other.count && self.bytes == other.bytes
    }
}

struct Addresses<'a> {
    datablocks: HashMap<u64, Option<Block<'a>>>,
    nested: HashMap<(usize, u64), Option<Block<'a>>>,
}

impl<'a> Addresses<'a> {
    fn index(blocks: &[Block<'a>]) -> Result<Self> {
        let mut datablocks = HashMap::new();
        let mut nested = HashMap::new();
        for block in blocks {
            let is_nested = &block.code == b"DATA";
            if !is_nested && !DATABLOCKS.contains(&block.code) {
                continue;
            }
            if block.address == 0 {
                return Err("missing Blender data address".into());
            }
            if !is_nested {
                datablocks
                    .entry(block.address)
                    .and_modify(|stored| *stored = None)
                    .or_insert(Some(*block));
                continue;
            }
            match nested.entry((block.datablock, block.address)) {
                Entry::Vacant(entry) => {
                    entry.insert(Some(*block));
                }
                Entry::Occupied(mut entry) => {
                    if entry
                        .get()
                        .is_some_and(|stored: Block<'a>| !stored.same_contents(block))
                    {
                        entry.insert(None);
                    }
                }
            }
        }
        Ok(Self { datablocks, nested })
    }
}

pub(super) struct Archive<'a> {
    pub version: u32,
    pub blocks: Vec<Block<'a>>,
    addresses: Addresses<'a>,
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
        let mut datablock = 0;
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
            if &code != b"DATA" {
                datablock = blocks.len();
            }
            blocks.push(Block {
                code,
                address,
                datablock,
                index,
                count,
                bytes: body,
            });
        }
        let dna = dna.ok_or("the Blender SDNA catalog is missing")?;
        if blocks.iter().any(|block| block.index >= dna.count) {
            return Err("invalid Blender block structure index".into());
        }
        Ok(Self {
            version,
            addresses: Addresses::index(&blocks)?,
            blocks,
            encoding,
            dna,
        })
    }

    pub fn record<'s>(&'s self, block: Block<'a>, owner: &'static str) -> Result<Record<'s, 'a>> {
        self.typed(block, owner, 1)?
            .next()
            .ok_or_else(|| format!("missing Blender {owner} record"))
    }

    pub fn resolve(&self, address: u64, code: &[u8; 4]) -> Result<Block<'a>> {
        let name = String::from_utf8_lossy(&code[..2]);
        match self.addresses.datablocks.get(&address) {
            Some(None) => Err(format!(
                "ambiguous Blender {name} address shared by more than one datablock"
            )),
            Some(Some(block)) if &block.code == code => Ok(*block),
            _ => Err(format!("unresolved or mismatched Blender {name} address")),
        }
    }

    pub fn is_linked(&self, address: u64) -> bool {
        self.resolve(address, b"ID\0\0").is_ok()
    }

    pub fn holds(&self, datablock: usize, address: u64) -> bool {
        self.addresses.nested.contains_key(&(datablock, address))
    }

    pub fn nested(&self, datablock: usize, address: u64) -> Result<Block<'a>> {
        match self.addresses.nested.get(&(datablock, address)) {
            Some(Some(block)) => Ok(*block),
            Some(None) => Err(
                "ambiguous Blender data address with different contents in one datablock".into(),
            ),
            None => Err("unresolved Blender data address within its datablock".into()),
        }
    }

    pub fn typed<'s>(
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
            .map(move |bytes| Record::new(self, structure.name, block.datablock, bytes)))
    }
}
