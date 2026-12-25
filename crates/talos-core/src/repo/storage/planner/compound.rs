//! Stream boundaries of Compound File Binary containers such as older SolidWorks and Inventor files.

use std::ops::Range;

use super::regions::{u16_at, u32_at, u64_at, Regions};

const MAGIC: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
const HEADER_LEN: usize = 512;
const HEADER_FAT_ENTRIES: usize = 109;
const ENTRY_LEN: usize = 128;
const MINI_CUTOFF: usize = 4096;
const FREE: u32 = 0xffff_ffff;
const END: u32 = 0xffff_fffe;
const FAT: u32 = 0xffff_fffd;
const DIFAT: u32 = 0xffff_fffc;
const MAX_REGULAR: usize = 0xffff_fffa;

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC)
}

struct Sectors<'a> {
    bytes: &'a [u8],
    size: usize,
    next: Vec<u32>,
    claimed: Vec<bool>,
}

/// Return the stream boundaries, or `None` when the container is damaged or unsupported.
pub(super) fn scan(bytes: &[u8]) -> Option<Regions> {
    let size = sector_size(bytes)?;
    let mut sectors = Sectors::open(bytes, size)?;

    let directory = sectors.chain(u32_at(bytes, 48)?)?;
    let entries = || {
        directory.iter().flat_map(|run| {
            bytes[sectors_range(run, size)]
                .chunks_exact(ENTRY_LEN)
                .collect::<Vec<_>>()
        })
    };
    let v3 = size == HEADER_LEN;
    let extent = |entry: &[u8]| -> Option<(u32, usize)> {
        let length = if v3 {
            u64::from(u32_at(entry, 120)?)
        } else {
            u64_at(entry, 120)?
        };
        Some((u32_at(entry, 116)?, usize::try_from(length).ok()?))
    };

    let mini_fat_sectors = u32_at(bytes, 64)? as usize;
    if mini_fat_sectors != 0 {
        let runs = sectors.chain(u32_at(bytes, 60)?)?;
        if runs.iter().map(Range::len).sum::<usize>() != mini_fat_sectors {
            return None;
        }
    }

    let mut regions = Regions::default();
    let mut mini_bytes = 0;
    for (position, entry) in entries().enumerate() {
        match (position, entry[66]) {
            (0, 5) => {
                let (start, length) = extent(entry)?;
                mini_bytes = length;
                sectors.add_stream(start, length, &mut regions)?;
            }
            (0, _) => return None,
            (_, 0 | 1) => {}
            (_, 2) => {
                let (start, length) = extent(entry)?;
                if length >= MINI_CUTOFF {
                    sectors.add_stream(start, length, &mut regions)?;
                } else if length > mini_bytes {
                    return None;
                }
            }
            _ => return None,
        }
    }
    regions.payloads.sort_unstable_by_key(|range| range.start);
    regions.records.sort_unstable();
    Some(regions)
}

fn sector_size(bytes: &[u8]) -> Option<usize> {
    let size = match (u16_at(bytes, 26)?, u16_at(bytes, 30)?) {
        (3, 9) => 512,
        (4, 12) => 4096,
        _ => return None,
    };
    let supported = bytes.len() > size
        && recognizes(bytes)
        && u16_at(bytes, 28)? == 0xfffe
        && u16_at(bytes, 32)? == 6
        && bytes[34..40] == [0; 6]
        && (size != HEADER_LEN || u32_at(bytes, 40)? == 0)
        && u32_at(bytes, 56)? as usize == MINI_CUTOFF
        && bytes.len() % size == 0;
    supported.then_some(size)
}

fn sectors_range(run: &Range<usize>, size: usize) -> Range<usize> {
    (run.start + 1) * size..(run.end + 1) * size
}

impl<'a> Sectors<'a> {
    fn open(bytes: &'a [u8], size: usize) -> Option<Self> {
        let count = bytes.len() / size - 1;
        let fat_count = u32_at(bytes, 44)? as usize;
        let difat_count = u32_at(bytes, 72)? as usize;
        let per_sector = size / 4;
        if count > MAX_REGULAR
            || fat_count > count
            || difat_count > count
            || fat_count.checked_mul(per_sector)? < count
        {
            return None;
        }
        let mut sectors = Self {
            bytes,
            size,
            next: Vec::new(),
            claimed: vec![false; count],
        };
        let mut listed: Vec<u32> = (0..HEADER_FAT_ENTRIES)
            .map(|i| u32_at(bytes, 76 + i * 4))
            .collect::<Option<_>>()?;
        let mut difat = Vec::new();
        let mut at = u32_at(bytes, 68)?;
        for _ in 0..difat_count {
            let start = sectors_range(&sectors.claim(at)?, size).start;
            difat.push(at);
            for i in 0..per_sector - 1 {
                listed.push(u32_at(bytes, start + i * 4)?);
            }
            at = u32_at(bytes, start + size - 4)?;
        }
        if !matches!(at, END | FREE)
            || listed.len() < fat_count
            || listed[fat_count..].iter().any(|&sector| sector != FREE)
        {
            return None;
        }
        listed.truncate(fat_count);
        let mut next = Vec::with_capacity(fat_count * per_sector);
        for &sector in &listed {
            let range = sectors_range(&sectors.claim(sector)?, size);
            next.extend(
                bytes[range]
                    .chunks_exact(4)
                    .map(|raw| u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])),
            );
        }
        let marked = |list: &[u32], mark| list.iter().all(|&s| next[s as usize] == mark);
        if !marked(&listed, FAT) || !marked(&difat, DIFAT) {
            return None;
        }
        sectors.next = next;
        Some(sectors)
    }

    fn claim(&mut self, sector: u32) -> Option<Range<usize>> {
        let sector = sector as usize;
        let claimed = self.claimed.get_mut(sector)?;
        (!std::mem::replace(claimed, true)).then_some(sector..sector + 1)
    }

    /// Follow a chain once, joining physically adjacent sectors.
    fn chain(&mut self, start: u32) -> Option<Vec<Range<usize>>> {
        let mut runs: Vec<Range<usize>> = Vec::new();
        let mut at = start;
        while at != END {
            let sector = self.claim(at)?;
            at = self.next[sector.start];
            match runs.last_mut() {
                Some(run) if run.end == sector.start => run.end = sector.end,
                _ => runs.push(sector),
            }
        }
        Some(runs)
    }

    fn add_stream(&mut self, start: u32, length: usize, regions: &mut Regions) -> Option<()> {
        if length == 0 {
            return Some(());
        }
        let runs = self.chain(start)?;
        let mut remaining = length;
        for run in &runs {
            if remaining == 0 {
                break;
            }
            let range = sectors_range(run, self.size);
            let used = remaining.min(range.len());
            let mut end = range.start + used;
            remaining -= used;
            let padded = range.start + used.next_multiple_of(self.size);
            if self.bytes[end..padded].iter().all(|&byte| byte == 0) {
                end = padded;
            }
            regions.records.push(range.start);
            regions.payloads.push(range.start..end);
        }
        (remaining == 0).then_some(())
    }
}
