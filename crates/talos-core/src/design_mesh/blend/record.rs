use super::super::Result;
use super::archive::Archive;
use super::dna::Member;

const MAX_CSTR: usize = 512;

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
    bytes: &'a [u8],
}

impl<'s, 'a> Record<'s, 'a> {
    pub(super) fn new(archive: &'s Archive<'a>, owner: &'a str, bytes: &'a [u8]) -> Self {
        Self {
            archive,
            owner,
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
        Ok(Self::new(self.archive, structure.name, raw))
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
        let block = self.archive.resolve(address, b"DATA")?;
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
}
