//! Member boundaries of single-disk, unencrypted ZIP archives such as FCStd, 3MF and F3Z.

use super::regions::{u16_at, u32_at, Regions};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const DESCRIPTOR: u32 = 0x0807_4b50;
const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const END_LEN: usize = 22;
const MAX_COMMENT: usize = u16::MAX as usize;
const ENCRYPTED: u16 = 1 | (1 << 6) | (1 << 13);
const HAS_DESCRIPTOR: u16 = 1 << 3;

struct Directory {
    start: usize,
    end: usize,
    entries: usize,
}

struct Member<'a> {
    offset: usize,
    flags: u16,
    method: u16,
    crc: u32,
    compressed: u32,
    expanded: u32,
    name: &'a [u8],
}

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    u32_at(bytes, 0) == Some(LOCAL)
}

/// Return the member boundaries, or `None` when the archive is damaged, ambiguous or unsupported.
pub(super) fn scan(bytes: &[u8]) -> Option<Regions> {
    let directory = find_directory(bytes)?;
    let mut members = read_members(bytes, &directory)?;
    members.sort_unstable_by_key(|member| member.offset);
    if members.first()?.offset != 0 {
        return None;
    }
    let mut regions = Regions::default();
    for (position, member) in members.iter().enumerate() {
        let limit = members
            .get(position + 1)
            .map_or(directory.start, |next| next.offset);
        regions.records.push(member.offset);
        let data = member.data(bytes)?;
        if data.end > limit || !member.descriptor_matches(&bytes[data.end..limit]) {
            return None;
        }
        regions.payloads.push(data);
    }
    regions.breaks.push(directory.start);
    Some(regions)
}

fn find_directory(bytes: &[u8]) -> Option<Directory> {
    let last = bytes.len().checked_sub(END_LEN)?;
    let mut ends = (last.saturating_sub(MAX_COMMENT)..=last).filter(|&at| {
        u32_at(bytes, at) == Some(END)
            && u16_at(bytes, at + 20).is_some_and(|len| usize::from(len) == last - at)
    });
    let end = ends.next()?;
    if ends.next().is_some() {
        return None;
    }
    let entries = u16_at(bytes, end + 10)?;
    let size = u32_at(bytes, end + 12)?;
    let start = u32_at(bytes, end + 16)?;
    let single_disk = u32_at(bytes, end + 4)? == 0 && u16_at(bytes, end + 8)? == entries;
    if !single_disk || matches!(entries, 0 | u16::MAX) || size == u32::MAX || start == u32::MAX {
        return None;
    }
    let (start, size, entries) = (start as usize, size as usize, usize::from(entries));
    if start.checked_add(size)? != end || size < entries * CENTRAL_LEN {
        return None;
    }
    Some(Directory {
        start,
        end,
        entries,
    })
}

fn read_members<'a>(bytes: &'a [u8], directory: &Directory) -> Option<Vec<Member<'a>>> {
    let table = &bytes[..directory.end];
    let mut members = Vec::with_capacity(directory.entries);
    let mut at = directory.start;
    for _ in 0..directory.entries {
        if u32_at(table, at)? != CENTRAL {
            return None;
        }
        let name_len = usize::from(u16_at(table, at + 28)?);
        let tail = usize::from(u16_at(table, at + 30)?) + usize::from(u16_at(table, at + 32)?);
        let disk = u16_at(table, at + 34)?;
        let offset = u32_at(table, at + 42)?;
        let name_at = at + CENTRAL_LEN;
        let member = Member {
            offset: offset as usize,
            flags: u16_at(table, at + 8)?,
            method: u16_at(table, at + 10)?,
            crc: u32_at(table, at + 16)?,
            compressed: u32_at(table, at + 20)?,
            expanded: u32_at(table, at + 24)?,
            name: table.get(name_at..name_at + name_len)?,
        };
        let zip64 = [member.compressed, member.expanded, offset].contains(&u32::MAX);
        let stored_mismatch = member.method == 0 && member.compressed != member.expanded;
        let misplaced = disk != 0 || member.offset >= directory.start;
        if zip64 || stored_mismatch || misplaced || member.flags & ENCRYPTED != 0 {
            return None;
        }
        members.push(member);
        at = name_at + name_len + tail;
    }
    (at == directory.end).then_some(members)
}

impl Member<'_> {
    fn data(&self, bytes: &[u8]) -> Option<std::ops::Range<usize>> {
        let at = self.offset;
        let flags = u16_at(bytes, at.checked_add(6)?)?;
        let name_len = usize::from(u16_at(bytes, at + 26)?);
        let extra_len = usize::from(u16_at(bytes, at + 28)?);
        let name_at = at + LOCAL_LEN;
        if u32_at(bytes, at)? != LOCAL
            || (flags ^ self.flags) & (ENCRYPTED | HAS_DESCRIPTOR) != 0
            || u16_at(bytes, at + 8)? != self.method
            || bytes.get(name_at..name_at + name_len)? != self.name
        {
            return None;
        }
        let deferred = flags & HAS_DESCRIPTOR != 0;
        for (field, expected) in [(14, self.crc), (18, self.compressed), (22, self.expanded)] {
            let actual = u32_at(bytes, at + field)?;
            if actual != expected && !(deferred && actual == 0) {
                return None;
            }
        }
        let start = name_at + name_len + extra_len;
        Some(start..start.checked_add(self.compressed as usize)?)
    }

    fn descriptor_matches(&self, gap: &[u8]) -> bool {
        if self.flags & HAS_DESCRIPTOR == 0 {
            return true;
        }
        let fields = [self.crc, self.compressed, self.expanded];
        let at = |base: usize| {
            fields
                .iter()
                .enumerate()
                .all(|(i, &field)| u32_at(gap, base + i * 4) == Some(field))
        };
        (u32_at(gap, 0) == Some(DESCRIPTOR) && at(4)) || at(0)
    }
}
