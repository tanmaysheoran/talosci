use std::collections::HashMap;

use super::compression::{crc32, deflate_exact, zstd_exact};
use crate::formats::input::{Budget, Bytes, Parse, Stop};
use crate::formats::report::WarningCode;

const LOCAL: &[u8] = b"PK\x03\x04";
const CENTRAL: &[u8] = b"PK\x01\x02";
const END: &[u8] = b"PK\x05\x06";
const END64: &[u8] = b"PK\x06\x06";
const LOCATOR64: &[u8] = b"PK\x06\x07";
const END_BYTES: usize = 22;
const MAX_COMMENT: usize = u16::MAX as usize;

#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub size: u64,
    pub compressed: u64,
    pub encrypted: bool,
    pub directory: bool,
    /// Why this member must never be opened, when its name is not safe.
    pub blocked: Option<&'static str>,
    checksum: u32,
    method: u16,
    offset: u64,
}

/// Validated ZIP central directory. Members are expanded one at a time in memory.
pub struct Archive<'a> {
    bytes: &'a [u8],
    pub members: Vec<Member>,
}

pub fn has_signature(head: &[u8]) -> bool {
    head.starts_with(LOCAL) || head.starts_with(END)
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8], budget: &mut Budget) -> Parse<Self> {
        let (count, start, end) = directory_range(bytes)?;
        if count > budget.limits.archive_entries as u64 {
            return Err(Stop::limit("the archive has too many entries"));
        }
        let mut input = Bytes::little(&bytes[..end]).at(start);
        let mut members = Vec::new();
        for _ in 0..count {
            members.push(central_entry(&mut input)?);
        }
        block_collisions(&mut members);
        for member in &members {
            if let Some(reason) = member.blocked {
                let text = format!("archive entry '{}': {reason}", member.name);
                budget.warn(WarningCode::UnsafePath, text);
            }
            if member.encrypted {
                budget.warn(WarningCode::Encrypted, "the archive has encrypted entries");
            }
        }
        Ok(Self { bytes, members })
    }

    pub fn files(&self) -> impl Iterator<Item = &Member> {
        let usable = |member: &&Member| !member.directory && member.blocked.is_none();
        self.members.iter().filter(usable)
    }

    pub fn file(&self, name: &str) -> Option<&Member> {
        self.files().find(|member| member.name == name)
    }

    pub fn expanded_size(&self) -> u64 {
        let sizes = self.members.iter().map(|member| member.size);
        sizes.fold(0, u64::saturating_add)
    }

    pub fn read(&self, member: &Member, budget: &mut Budget) -> Parse<Vec<u8>> {
        if let Some(reason) = member.blocked {
            return Err(Stop::invalid(reason));
        }
        if member.encrypted {
            return Err(Stop::unsupported("the archive entry is encrypted"));
        }
        let packed = self.packed(member)?;
        match member.method {
            0 => {
                budget.check_time()?;
                if member.size != member.compressed || crc32(packed) != member.checksum {
                    return Err(Stop::invalid("an archive entry fails its integrity check"));
                }
                if member.size > budget.limits.member_bytes {
                    return Err(Stop::limit("an archive entry exceeds the member limit"));
                }
                Ok(packed.to_vec())
            }
            8 => deflate_exact(packed, member.size, Some(member.checksum), budget),
            93 => zstd_exact(packed, member.size, Some(member.checksum), budget),
            _ => Err(Stop::unsupported(
                "the archive entry uses an unsupported compression method",
            )),
        }
    }

    fn packed(&self, member: &Member) -> Parse<&'a [u8]> {
        let offset = usize::try_from(member.offset).map_err(|_| Stop::invalid("bad offset"))?;
        let mut input = Bytes::little(self.bytes).at(offset);
        if input.take(4)? != LOCAL {
            return Err(Stop::invalid("an archive entry has no local header"));
        }
        input.skip(4)?;
        let method = input.u16()?;
        input.skip(16)?;
        let name = usize::from(input.u16()?);
        let extra = usize::from(input.u16()?);
        let name = String::from_utf8_lossy(input.take(name)?).replace('\\', "/");
        input.skip(extra)?;
        if method != member.method || name != member.name {
            return Err(Stop::invalid(
                "an archive entry disagrees with the directory",
            ));
        }
        let length = usize::try_from(member.compressed);
        input.take(length.map_err(|_| Stop::invalid("bad entry size"))?)
    }
}

fn directory_range(bytes: &[u8]) -> Parse<(u64, usize, usize)> {
    let missing = || Stop::invalid("the archive has no complete directory");
    let last = bytes.len().checked_sub(END_BYTES).ok_or_else(missing)?;
    let first = last.saturating_sub(MAX_COMMENT);
    let end = (first..=last)
        .rev()
        .find(|at| {
            let comment = u16::from_le_bytes([bytes[at + 20], bytes[at + 21]]);
            bytes[*at..].starts_with(END) && at + END_BYTES + usize::from(comment) == bytes.len()
        })
        .ok_or_else(missing)?;
    let mut input = Bytes::little(bytes).at(end + 4);
    let disks = input.u32()?;
    let here = input.u16()?;
    let mut count = u64::from(input.u16()?);
    let mut size = u64::from(input.u32()?);
    let mut start = u64::from(input.u32()?);
    let mut limit = end;
    if disks != 0 || u64::from(here) != count {
        return Err(Stop::unsupported("the archive spans several disks"));
    }
    let locator = end
        .checked_sub(20)
        .filter(|at| bytes[*at..].starts_with(LOCATOR64));
    if let Some(at) = locator {
        let position = Bytes::little(bytes).at(at + 8).size(8)?;
        let mut input = Bytes::little(bytes).at(position);
        if input.take(4)? != END64 {
            return Err(missing());
        }
        input.skip(28)?;
        count = input.u64()?;
        size = input.u64()?;
        start = input.u64()?;
        limit = position;
    }
    let stop = start.checked_add(size).filter(|stop| *stop <= limit as u64);
    let stop = stop.ok_or_else(missing)?;
    Ok((count, start as usize, stop as usize))
}

fn central_entry(input: &mut Bytes) -> Parse<Member> {
    if input.take(4)? != CENTRAL {
        return Err(Stop::invalid("the archive directory is damaged"));
    }
    input.skip(4)?;
    let flags = input.u16()?;
    let method = input.u16()?;
    input.skip(4)?;
    let checksum = input.u32()?;
    let mut compressed = u64::from(input.u32()?);
    let mut size = u64::from(input.u32()?);
    let name = usize::from(input.u16()?);
    let extra = usize::from(input.u16()?);
    let comment = usize::from(input.u16()?);
    input.skip(8)?;
    let mut offset = u64::from(input.u32()?);
    let raw = String::from_utf8_lossy(input.take(name)?).into_owned();
    let mut fields = Bytes::little(input.take(extra)?);
    input.skip(comment)?;
    while fields.remaining() >= 4 {
        let id = fields.u16()?;
        let length = usize::from(fields.u16()?);
        let mut field = Bytes::little(fields.take(length)?);
        if id == 1 {
            for value in [&mut size, &mut compressed, &mut offset] {
                if *value == u64::from(u32::MAX) {
                    *value = field.u64()?;
                }
            }
        }
    }
    let name = raw.replace('\\', "/");
    Ok(Member {
        blocked: unsafe_name(&name),
        directory: name.ends_with('/'),
        encrypted: flags & 1 != 0,
        name,
        size,
        compressed,
        checksum,
        method,
        offset,
    })
}

fn unsafe_name(name: &str) -> Option<&'static str> {
    let path = name.strip_suffix('/').unwrap_or(name);
    if path.is_empty() || path.chars().any(char::is_control) {
        Some("the name is empty or has control characters")
    } else if path.starts_with('/') || path.contains(':') {
        Some("the name is absolute")
    } else if path.split('/').any(|part| part == "..") {
        Some("the name leaves the archive")
    } else {
        None
    }
}

fn block_collisions(members: &mut [Member]) {
    let key = |member: &Member| {
        let parts = member.name.split('/');
        let parts: Vec<_> = parts
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        parts.join("/").to_lowercase()
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    for member in members.iter() {
        *seen.entry(key(member)).or_default() += 1;
    }
    for member in members {
        if seen[&key(member)] > 1 && member.blocked.is_none() {
            member.blocked = Some("the name appears more than once");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::input::Limits;

    #[test]
    fn zstd_zip_member_round_trips_with_crc_check() {
        let name = b"Asset/data.bin";
        let payload = b"zstd zip member payload";
        let packed = zstd::encode_all(&payload[..], 3).unwrap();
        let sum = crc32(payload);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(LOCAL);
        bytes.extend_from_slice(&20u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&93u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&sum.to_le_bytes());
        bytes.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&packed);

        let cd_offset = bytes.len() as u32;
        bytes.extend_from_slice(CENTRAL);
        bytes.extend_from_slice(&20u16.to_le_bytes());
        bytes.extend_from_slice(&20u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&93u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&sum.to_le_bytes());
        bytes.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(name);
        let cd_size = bytes.len() as u32 - cd_offset;

        bytes.extend_from_slice(END);
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&cd_size.to_le_bytes());
        bytes.extend_from_slice(&cd_offset.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());

        let limits = Limits::default();
        let mut budget = Budget::new(&limits);
        let archive = Archive::open(&bytes, &mut budget).unwrap();
        let member = archive.file("Asset/data.bin").unwrap();
        assert_eq!(archive.read(member, &mut budget).unwrap(), payload);
    }
}
