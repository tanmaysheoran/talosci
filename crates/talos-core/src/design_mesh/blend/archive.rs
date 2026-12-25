use super::super::Result;
use super::dna::{Dna, Encoding, Member, Reader};
use std::collections::HashMap;

const MAX_BLOCKS: usize = 100_000;
const INDEXED: &[[u8; 4]] = &[*b"OB\0\0", *b"ME\0\0", *b"MA\0\0", *b"DATA", *b"ID\0\0"];

#[derive(Clone, Copy)]
pub(super) struct Block<'a> {
    pub code: [u8; 4],
    pub address: u64,
    index: usize,
    count: usize,
    bytes: &'a [u8],
}

pub(super) struct Archive<'a> {
    pub version: u32,
    pub blocks: Vec<Block<'a>>,
    addresses: HashMap<u64, Block<'a>>,
    encoding: Encoding,
    dna: Dna<'a>,
}

impl<'a> Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        if !bytes.starts_with(b"BLENDER") {
            return Err("the Blender file header is missing".into());
        }
        let encoding = Encoding {
            pointer: match bytes.get(7) {
                Some(b'_') => 4,
                Some(b'-') => 8,
                _ => return Err("unsupported Blender pointer or header layout".into()),
            },
            big: match bytes.get(8) {
                Some(b'v') => false,
                Some(b'V') => true,
                _ => return Err("invalid Blender byte order".into()),
            },
        };
        let version = bytes
            .get(9..12)
            .filter(|raw| raw.iter().all(u8::is_ascii_digit))
            .and_then(|raw| std::str::from_utf8(raw).ok()?.parse::<u32>().ok())
            .ok_or("Blender file version is missing or invalid")?;
        if !(248..=279).contains(&version) {
            return Err(format!(
                "unsupported Blender {version} mesh layout; supported releases are 2.48–2.79"
            ));
        }
        let mut input = Reader {
            remaining: &bytes[12..],
            encoding,
        };
        let mut blocks = Vec::new();
        let mut dna = None;
        loop {
            if blocks.len() >= MAX_BLOCKS {
                return Err("Blender block count exceeds the scene limit".into());
            }
            let code: [u8; 4] = input.take(4)?.try_into().expect("four bytes");
            let length = input.number(4)?;
            let address = encoding.uint(input.take(encoding.pointer)?)?;
            let index = input.number(4)?;
            let count = input.number(4)?;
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
        let mut records = self.typed(block, owner, 1)?;
        records
            .next()
            .ok_or_else(|| format!("missing Blender {owner} record"))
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
        if block.index != 0 || block.count != 1 || block.bytes.len() != length.next_multiple_of(4) {
            return Err("invalid Blender raw data block shape".into());
        }
        Ok(&block.bytes[..length])
    }

    pub fn pointer_array(&self, address: u64, count: usize) -> Result<Vec<u64>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        self.raw_data(address, count * self.encoding.pointer)?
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
            .map(move |bytes| Record {
                archive: self,
                owner,
                bytes,
            }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Record<'s, 'a> {
    archive: &'s Archive<'a>,
    owner: &'static str,
    bytes: &'a [u8],
}

impl<'a> Record<'_, 'a> {
    fn field(self, path: &[&str]) -> Result<(Member<'a>, &'a [u8])> {
        let member =
            self.archive.dna.field(self.owner, path).ok_or_else(|| {
                format!("missing Blender {}.{} member", self.owner, path.join("."))
            })?;
        let data = self
            .bytes
            .get(member.offset..member.offset + member.length)
            .ok_or("Blender SDNA member is outside its record")?;
        Ok((member, data))
    }

    pub fn has(self, name: &str) -> bool {
        self.archive.dna.field(self.owner, &[name]).is_some()
    }

    pub fn uint(self, name: &str) -> Result<u32> {
        let (member, raw) = self.field(&[name])?;
        if member.pointer
            || !matches!(
                member.kind,
                "char" | "uchar" | "short" | "ushort" | "int" | "uint"
            )
            || !matches!(raw.len(), 1 | 2 | 4)
        {
            return Err("invalid Blender integer member".into());
        }
        Ok(self.archive.encoding.uint(raw)? as u32)
    }

    pub fn float_array<const N: usize>(self, name: &str) -> Result<[f32; N]> {
        let (member, raw) = self.field(&[name])?;
        if member.pointer || member.kind != "float" || raw.len() != N * 4 {
            return Err("invalid Blender floating-point member".into());
        }
        let mut out = [0.0; N];
        for (destination, source) in out.iter_mut().zip(raw.chunks_exact(4)) {
            *destination = f32::from_bits(self.archive.encoding.uint(source)? as u32);
            if !destination.is_finite() {
                return Err("non-finite Blender floating-point member".into());
            }
        }
        Ok(out)
    }

    pub fn pointer(self, path: &[&str]) -> Result<u64> {
        let (member, raw) = self.field(path)?;
        if !member.pointer || raw.len() != self.archive.encoding.pointer {
            return Err("invalid Blender pointer member".into());
        }
        self.archive.encoding.uint(raw)
    }

    pub fn nonzero_pointers(self, name: &str) -> Result<bool> {
        let (member, raw) = self.field(&[name])?;
        if !member.pointer {
            return Err("invalid Blender pointer array member".into());
        }
        Ok(raw.iter().any(|&byte| byte != 0))
    }

    pub fn id(self, prefix: &[u8; 2]) -> Result<String> {
        let (member, raw) = self.field(&["id", "name"])?;
        if member.pointer || member.kind != "char" || !raw.starts_with(prefix) {
            return Err("invalid Blender datablock name or ID type".into());
        }
        let end = raw
            .iter()
            .position(|&byte| byte == 0)
            .ok_or("Blender datablock name is not terminated")?;
        if !(3..=66).contains(&end) {
            return Err("invalid Blender datablock name length".into());
        }
        Ok(String::from_utf8_lossy(&raw[2..end])
            .chars()
            .map(|c| if c.is_control() { '\u{fffd}' } else { c })
            .collect())
    }
}
