use super::super::{Result, MAX_VERTICES};
use super::archive::{Archive, Block};
use super::dna::Member;

const MAX_CSTR: usize = 512;
const MAX_RAW_ITEMS: usize = 3 * MAX_VERTICES;

fn is_int_kind(kind: &str) -> bool {
    matches!(
        kind,
        "char"
            | "uchar"
            | "short"
            | "ushort"
            | "int"
            | "uint"
            | "bool"
            | "int8_t"
            | "uint8_t"
            | "int16_t"
            | "uint16_t"
            | "int32_t"
            | "uint32_t"
            | "int64_t"
            | "uint64_t"
    )
}

fn sanitize_cstr(raw: &[u8]) -> String {
    let end = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end])
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct Record<'s, 'a> {
    archive: &'s Archive<'a>,
    owner: &'a str,
    datablock: usize,
    bytes: &'a [u8],
}

impl<'s, 'a> Record<'s, 'a> {
    pub(super) fn new(
        archive: &'s Archive<'a>,
        owner: &'a str,
        datablock: usize,
        bytes: &'a [u8],
    ) -> Self {
        Self {
            archive,
            owner,
            datablock,
            bytes,
        }
    }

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

    pub fn is_pointer(self, name: &str) -> Result<bool> {
        Ok(self.field(&[name])?.0.pointer)
    }

    pub fn substruct(self, name: &str) -> Result<Self> {
        let (member, raw) = self.field(&[name])?;
        if member.pointer {
            return Err(format!(
                "Blender {}.{} is not an embedded struct",
                self.owner, name
            ));
        }
        let structure = self.archive.dna.structure(member.kind)?;
        if raw.len() != structure.length {
            return Err(format!(
                "invalid Blender {}.{} struct size",
                self.owner, name
            ));
        }
        Ok(Self::new(self.archive, structure.name, self.datablock, raw))
    }

    pub fn uint(self, name: &str) -> Result<u32> {
        let (member, raw) = self.field(&[name])?;
        if member.pointer || !is_int_kind(member.kind) || !matches!(raw.len(), 1 | 2 | 4 | 8) {
            return Err("invalid Blender integer member".into());
        }
        u32::try_from(self.archive.encoding.uint(raw)?)
            .map_err(|_| "Blender integer member overflows u32".into())
    }

    pub fn i32(self, name: &str) -> Result<i32> {
        let (member, raw) = self.field(&[name])?;
        if member.pointer || !is_int_kind(member.kind) || !matches!(raw.len(), 1 | 2 | 4 | 8) {
            return Err("invalid Blender signed integer member".into());
        }
        let bits = self.archive.encoding.uint(raw)?;
        let signed = match (member.kind, raw.len()) {
            ("char" | "int8_t", 1) => i64::from(bits as u8 as i8),
            ("short" | "int16_t", 2) => i64::from(bits as u16 as i16),
            ("int" | "int32_t", 4) => i64::from(bits as u32 as i32),
            ("int64_t", 8) => bits as i64,
            _ => i64::try_from(bits).map_err(|_| "Blender integer member overflows i32")?,
        };
        i32::try_from(signed).map_err(|_| "Blender integer member overflows i32".into())
    }

    pub fn f32(self, name: &str) -> Result<f32> {
        Ok(self.float_array::<1>(name)?[0])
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

    pub fn cstr(self, name: &str) -> Result<String> {
        let (member, raw) = self.field(&[name])?;
        if member.kind != "char" {
            return Err(format!(
                "invalid Blender char member {}.{}",
                self.owner, name
            ));
        }
        if !member.pointer {
            return Ok(sanitize_cstr(raw));
        }
        if raw.len() != self.archive.encoding.pointer {
            return Err("invalid Blender string pointer member".into());
        }
        let address = self.archive.encoding.uint(raw)?;
        if address == 0 {
            return Ok(String::new());
        }
        let block = self.nested(address)?;
        Ok(sanitize_cstr(
            &block.bytes[..block.bytes.len().min(MAX_CSTR)],
        ))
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
        if !(3..=258).contains(&end) {
            return Err("invalid Blender datablock name length".into());
        }
        Ok(sanitize_cstr(&raw[2..end]))
    }

    pub fn holds(self, address: u64) -> bool {
        self.archive.holds(self.datablock, address)
    }

    fn nested(self, address: u64) -> Result<Block<'a>> {
        self.archive.nested(self.datablock, address)
    }

    pub fn record_at(self, address: u64, owner: &'static str) -> Result<Self> {
        let block = self.nested(address)?;
        let structure = self.archive.dna.structure(owner)?;
        if block.index != structure.index
            || block.count == 0
            || structure.length == 0
            || structure.length.checked_mul(block.count) != Some(block.bytes.len())
        {
            return Err(format!("invalid Blender {owner} block shape or count"));
        }
        Ok(Self::new(
            self.archive,
            structure.name,
            self.datablock,
            &block.bytes[..structure.length],
        ))
    }

    pub fn array(
        self,
        address: u64,
        owner: &'static str,
        count: usize,
    ) -> Result<impl Iterator<Item = Self>> {
        self.archive.typed(self.nested(address)?, owner, count)
    }

    pub fn raw_data(self, address: u64, length: usize) -> Result<&'a [u8]> {
        let block = self.nested(address)?;
        if block.index != 0
            || (block.count != 1 && block.count != length)
            || block.bytes.len() < length
            || block.bytes.len() > length.next_multiple_of(4)
        {
            return Err("invalid Blender raw data block shape".into());
        }
        Ok(&block.bytes[..length])
    }

    pub fn raw_floats(self, address: u64, count: usize) -> Result<Vec<f32>> {
        let raw = self.raw_words(address, count)?;
        raw.chunks_exact(4)
            .map(|chunk| {
                let value = f32::from_bits(self.archive.encoding.uint(chunk)? as u32);
                if value.is_finite() {
                    Ok(value)
                } else {
                    Err("non-finite Blender floating-point data".into())
                }
            })
            .collect()
    }

    pub fn raw_i32s(self, address: u64, count: usize) -> Result<Vec<i32>> {
        let raw = self.raw_words(address, count)?;
        raw.chunks_exact(4)
            .map(|chunk| Ok(self.archive.encoding.uint(chunk)? as u32 as i32))
            .collect()
    }

    fn raw_words(self, address: u64, count: usize) -> Result<&'a [u8]> {
        if count > MAX_RAW_ITEMS {
            return Err("Blender raw array exceeds the scene limit".into());
        }
        let byte_len = count
            .checked_mul(4)
            .ok_or("Blender raw array size overflows")?;
        self.nested(address)?
            .bytes
            .get(..byte_len)
            .ok_or_else(|| "truncated Blender raw array block".into())
    }

    pub fn pointer_array(self, address: u64, count: usize) -> Result<Vec<u64>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let pointer = self.archive.encoding.pointer;
        let byte_len = count
            .checked_mul(pointer)
            .ok_or("Blender pointer array size overflows")?;
        let block = self.nested(address)?;
        if block.index != 0
            || (block.count != 1 && block.count != count)
            || block.bytes.len() < byte_len
            || block.bytes.len() > byte_len.next_multiple_of(4)
        {
            return Err("invalid Blender pointer array block shape".into());
        }
        block.bytes[..byte_len]
            .chunks_exact(pointer)
            .map(|raw| self.archive.encoding.uint(raw))
            .collect()
    }
}
