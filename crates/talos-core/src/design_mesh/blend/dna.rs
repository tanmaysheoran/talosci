use super::super::Result;
use std::collections::HashMap;

const MAX_CATALOG_ITEMS: usize = 65_536;
const OPTIONAL: &[&str] = &["FileGlobal", "Scene", "ViewLayer", "Base"];
const WANTED: &[&str] = &[
    "ID",
    "Object",
    "Mesh",
    "MVert",
    "MFace",
    "MLoop",
    "MPoly",
    "Material",
    "CustomData",
    "CustomDataLayer",
    "AttributeStorage",
    "Attribute",
    "AttributeArray",
    "AttributeSingle",
    "ListBase",
    "bNodeTree",
    "bNode",
    "bNodeSocket",
    "bNodeSocketValueRGBA",
];

#[derive(Clone, Copy)]
pub(super) struct Encoding {
    pub big: bool,
    pub pointer: usize,
}

impl Encoding {
    pub fn uint(self, raw: &[u8]) -> Result<u64> {
        let mut bytes = [0; 8];
        match raw.len() {
            1 | 2 | 4 | 8 => {}
            _ => return Err("invalid Blender integer width".into()),
        }
        if self.big {
            bytes[8 - raw.len()..].copy_from_slice(raw);
            Ok(u64::from_be_bytes(bytes))
        } else {
            bytes[..raw.len()].copy_from_slice(raw);
            Ok(u64::from_le_bytes(bytes))
        }
    }
}

pub(super) struct Reader<'a> {
    pub remaining: &'a [u8],
    pub encoding: Encoding,
}

impl<'a> Reader<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (raw, remaining) = self
            .remaining
            .split_at_checked(n)
            .ok_or("truncated Blender data")?;
        self.remaining = remaining;
        Ok(raw)
    }

    pub fn number(&mut self, width: usize) -> Result<usize> {
        let raw = self.take(width)?;
        usize::try_from(self.encoding.uint(raw)?)
            .map_err(|_| "Blender size is not addressable".into())
    }

    fn tag(&mut self, tag: &[u8; 4]) -> Result<()> {
        if self.take(4)? != tag {
            return Err("invalid Blender SDNA tag".into());
        }
        Ok(())
    }

    fn align(&mut self, total: usize) -> Result<()> {
        let padding = (4 - (total - self.remaining.len()) % 4) % 4;
        self.take(padding)?;
        Ok(())
    }

    fn string_table(&mut self, total: usize) -> Result<Vec<&'a str>> {
        let count = bounded_count(self, 1)?;
        let mut table = Vec::new();
        for _ in 0..count {
            let raw = self
                .remaining
                .iter()
                .take(1024)
                .position(|&byte| byte == 0)
                .ok_or("unterminated or oversized Blender SDNA name")?;
            let text =
                std::str::from_utf8(self.take(raw)?).map_err(|_| "invalid Blender SDNA name")?;
            self.take(1)?;
            if text.is_empty() {
                return Err("empty Blender SDNA name".into());
            }
            table.push(text);
        }
        self.align(total)?;
        Ok(table)
    }
}

fn bounded_count(input: &mut Reader<'_>, bytes_per_item: usize) -> Result<usize> {
    let count = input.number(4)?;
    if count > MAX_CATALOG_ITEMS || count > input.remaining.len() / bytes_per_item {
        return Err("invalid or over-budget Blender SDNA count".into());
    }
    Ok(count)
}

#[derive(Clone, Copy)]
pub(super) struct Member<'a> {
    pub kind: &'a str,
    pub length: usize,
    pub offset: usize,
    pub pointer: bool,
}

pub(super) struct Structure<'a> {
    pub name: &'a str,
    pub index: usize,
    pub length: usize,
    members: HashMap<&'a str, Member<'a>>,
}

impl<'a> Structure<'a> {
    fn push(
        &mut self,
        declaration: &'a str,
        kind: &'a str,
        width: usize,
        offset: usize,
        encoding: Encoding,
    ) -> Result<usize> {
        let (name, items, pointer) =
            declarator(declaration).ok_or("invalid Blender SDNA member")?;
        let width = if pointer { encoding.pointer } else { width };
        let length = width
            .checked_mul(items)
            .ok_or("Blender SDNA member size overflows")?;
        let member = Member {
            kind,
            length,
            offset,
            pointer,
        };
        if width == 0 || self.members.insert(name, member).is_some() {
            return Err("invalid or duplicate Blender SDNA member".into());
        }
        offset
            .checked_add(length)
            .ok_or_else(|| "Blender SDNA member offset overflows".into())
    }
}

pub(super) struct Dna<'a> {
    structures: HashMap<&'a str, Structure<'a>>,
    pub count: usize,
}

impl<'a> Dna<'a> {
    pub fn parse(bytes: &'a [u8], encoding: Encoding) -> Result<Self> {
        let total = bytes.len();
        let mut input = Reader {
            remaining: bytes,
            encoding,
        };
        input.tag(b"SDNA")?;
        input.tag(b"NAME")?;
        let names = input.string_table(total)?;
        input.tag(b"TYPE")?;
        let types = input.string_table(total)?;
        input.tag(b"TLEN")?;
        let lengths = (0..types.len())
            .map(|_| input.number(2))
            .collect::<Result<Vec<_>>>()?;
        input.align(total)?;
        input.tag(b"STRC")?;
        let count = bounded_count(&mut input, 4)?;
        let mut structures = HashMap::new();
        for index in 0..count {
            let type_index = input.number(2)?;
            let name = *types
                .get(type_index)
                .ok_or("invalid Blender SDNA structure type")?;
            let member_count = input.number(2)?;
            let mut structure = Structure {
                name,
                index,
                length: lengths[type_index],
                members: HashMap::new(),
            };
            let optional = OPTIONAL.contains(&name);
            let wanted = optional || WANTED.contains(&name);
            let mut layout = Ok(0);
            for _ in 0..member_count {
                let member_type = input.number(2)?;
                let member_name = input.number(2)?;
                let kind = *types
                    .get(member_type)
                    .ok_or("invalid Blender SDNA member type")?;
                let declaration = *names
                    .get(member_name)
                    .ok_or("invalid Blender SDNA member name")?;
                if wanted {
                    let width = lengths[member_type];
                    layout = layout.and_then(|offset| {
                        structure.push(declaration, kind, width, offset, encoding)
                    });
                }
            }
            if !wanted {
                continue;
            }
            let valid = layout.and_then(|offset| {
                (offset == structure.length)
                    .then_some(())
                    .ok_or_else(|| format!("invalid Blender SDNA layout for {name}"))
            });
            match valid {
                Err(_) if optional => continue,
                valid => valid?,
            }
            if structures.insert(name, structure).is_some() {
                return Err(format!("duplicate Blender SDNA structure {name}"));
            }
        }
        if !input.remaining.is_empty() {
            return Err("unexpected data after Blender SDNA catalog".into());
        }
        Ok(Self { structures, count })
    }

    pub fn structure(&self, name: &str) -> Result<&Structure<'a>> {
        self.structures
            .get(name)
            .ok_or_else(|| format!("Blender SDNA structure {name} is missing"))
    }

    pub fn field(&self, mut owner: &'a str, path: &[&str]) -> Option<Member<'a>> {
        let mut offset = 0;
        for (index, name) in path.iter().enumerate() {
            let mut member = *self.structures.get(owner)?.members.get(name)?;
            offset += member.offset;
            if index == path.len() - 1 {
                member.offset = offset;
                return Some(member);
            }
            if member.pointer || member.length != self.structures.get(member.kind)?.length {
                return None;
            }
            owner = member.kind;
        }
        None
    }
}

fn declarator(raw: &str) -> Option<(&str, usize, bool)> {
    let pointer = raw.starts_with(['*', '(']);
    let raw = raw.trim_start_matches(['*', '(']);
    let (name, suffix) = raw.split_at(raw.find(['[', ')']).unwrap_or(raw.len()));
    if suffix.starts_with(")(") {
        return (!name.is_empty()).then_some((name, 1, true));
    }
    let mut count = 1usize;
    for dimension in suffix.split('[').skip(1) {
        count = count.checked_mul(dimension.strip_suffix(']')?.parse().ok()?)?;
    }
    (!name.is_empty() && count != 0).then_some((name, count, pointer))
}
