use std::collections::HashMap;

use crate::formats::input::{Bytes, Parse, Stop};

const MAX_NAMES: usize = 1 << 20;

struct Field {
    kind: usize,
    name: usize,
}

struct Struct {
    kind: usize,
    fields: Vec<Field>,
}

/// Structure catalog stored in a Blender file's `DNA1` block.
pub struct Dna<'a> {
    names: Vec<&'a [u8]>,
    kinds: Vec<&'a [u8]>,
    sizes: Vec<usize>,
    structs: Vec<Struct>,
    by_name: HashMap<&'a [u8], usize>,
    pointer: usize,
}

fn tag(input: &mut Bytes, expected: &[u8]) -> Parse<()> {
    if input.take(4)? != expected {
        return Err(Stop::invalid("the Blender structure catalog is damaged"));
    }
    Ok(())
}

fn strings<'a>(input: &mut Bytes<'a>) -> Parse<Vec<&'a [u8]>> {
    let count = input.size(4)?;
    if count > MAX_NAMES {
        return Err(Stop::limit("the Blender structure catalog is too large"));
    }
    let names = (0..count).map(|_| input.c_string()).collect::<Parse<_>>()?;
    input.align(4)?;
    Ok(names)
}

impl<'a> Dna<'a> {
    pub fn parse(bytes: &'a [u8], big: bool, pointer: usize) -> Parse<Self> {
        let invalid = || Stop::invalid("the Blender structure catalog is damaged");
        let mut input = Bytes::with_order(bytes, big);
        tag(&mut input, b"SDNA")?;
        tag(&mut input, b"NAME")?;
        let names = strings(&mut input)?;
        tag(&mut input, b"TYPE")?;
        let kinds = strings(&mut input)?;
        tag(&mut input, b"TLEN")?;
        let sizes = kinds.iter().map(|_| input.size(2));
        let sizes: Vec<usize> = sizes.collect::<Parse<_>>()?;
        input.align(4)?;
        tag(&mut input, b"STRC")?;
        let count = input.size(4)?;
        let mut structs = Vec::new();
        let mut by_name = HashMap::new();
        for index in 0..count.min(MAX_NAMES) {
            let kind = input.size(2)?;
            by_name.insert(*kinds.get(kind).ok_or_else(invalid)?, index);
            let mut fields = Vec::new();
            for _ in 0..input.u16()? {
                let kind = input.size(2)?;
                let name = input.size(2)?;
                if kind >= kinds.len() || name >= names.len() {
                    return Err(invalid());
                }
                fields.push(Field { kind, name });
            }
            structs.push(Struct { kind, fields });
        }
        Ok(Self {
            names,
            kinds,
            sizes,
            structs,
            by_name,
            pointer,
        })
    }

    /// Byte offset and length of a member, following nested structures such as `id.name`.
    pub fn field(&self, owner: &str, path: &[&str]) -> Option<(usize, usize)> {
        let mut current = *self.by_name.get(owner.as_bytes())?;
        let mut offset = 0usize;
        for (depth, wanted) in path.iter().enumerate() {
            let mut found = None;
            for field in &self.structs[current].fields {
                let (base, count, pointer) = declarator(self.names[field.name])?;
                let unit = if pointer {
                    self.pointer
                } else {
                    self.sizes[field.kind]
                };
                let length = unit.checked_mul(count)?;
                if base == wanted.as_bytes() {
                    found = Some((field.kind, length));
                    break;
                }
                offset = offset.checked_add(length)?;
            }
            let (kind, length) = found?;
            if depth + 1 == path.len() {
                return Some((offset, length));
            }
            current = *self.by_name.get(self.kinds[kind])?;
        }
        None
    }

    pub fn size(&self, owner: &str) -> Option<usize> {
        let index = *self.by_name.get(owner.as_bytes())?;
        Some(self.sizes[self.structs[index].kind])
    }

    pub fn struct_name(&self, index: usize) -> Option<&str> {
        let kind = self.structs.get(index)?.kind;
        std::str::from_utf8(self.kinds[kind]).ok()
    }
}

fn declarator(raw: &[u8]) -> Option<(&[u8], usize, bool)> {
    let pointer = raw.starts_with(b"*") || raw.starts_with(b"(");
    let start = raw.iter().position(|byte| !matches!(byte, b'*' | b'('))?;
    let rest = &raw[start..];
    let end = rest.iter().position(|byte| matches!(byte, b'[' | b')'));
    let (base, suffix) = rest.split_at(end.unwrap_or(rest.len()));
    let mut count = 1usize;
    for part in suffix.split(|byte| *byte == b'[').skip(1) {
        let digits = part.strip_suffix(b"]")?;
        let size: usize = std::str::from_utf8(digits).ok()?.parse().ok()?;
        count = count.checked_mul(size)?;
    }
    Some((base, count, pointer))
}

#[cfg(test)]
mod tests {
    use super::declarator;

    #[test]
    fn declarators_report_their_name_length_and_indirection() {
        assert_eq!(declarator(b"name[66]"), Some((&b"name"[..], 66, false)));
        assert_eq!(declarator(b"mat[4][4]"), Some((&b"mat"[..], 16, false)));
        assert_eq!(declarator(b"**links[2]"), Some((&b"links"[..], 2, true)));
        assert_eq!(declarator(b"(*run)()"), Some((&b"run"[..], 1, true)));
        assert_eq!(declarator(b"name[x]"), None);
    }
}
