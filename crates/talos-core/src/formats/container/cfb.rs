use std::collections::HashSet;

use crate::formats::input::{Budget, Bytes, Parse, Stop};

const SIGNATURE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const HEADER_BYTES: usize = 512;
const LAST_SECTOR: u32 = 0xffff_fffa;
const END_OF_CHAIN: u32 = 0xffff_fffe;
const NO_ENTRY: u32 = u32::MAX;
const ENTRY_BYTES: usize = 128;
const MINI_SECTOR: usize = 64;

#[derive(Debug, Clone)]
pub struct Stream {
    /// Slash-joined storage path without the root entry.
    pub path: String,
    pub storage: bool,
    pub size: u64,
    start: u32,
}

/// Validated OLE compound file directory.
pub struct CompoundFile<'a> {
    bytes: &'a [u8],
    sector: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini_stream: Vec<u8>,
    mini_cutoff: u64,
    pub root_class: String,
    pub entries: Vec<Stream>,
}

pub fn has_signature(head: &[u8]) -> bool {
    head.starts_with(SIGNATURE)
}

fn damaged() -> Stop {
    Stop::invalid("the compound file is damaged")
}

fn sector_at(bytes: &[u8], size: usize, index: u32) -> Parse<&[u8]> {
    let start = (index as usize)
        .checked_add(1)
        .and_then(|index| index.checked_mul(size))
        .ok_or_else(damaged)?;
    bytes.get(start..start + size).ok_or_else(damaged)
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let word = |raw: &[u8]| u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    bytes.chunks_exact(4).map(word)
}

fn chain(fat: &[u32], start: u32) -> Parse<Vec<u32>> {
    let mut sectors = Vec::new();
    let mut next = start;
    while next != END_OF_CHAIN {
        if next >= LAST_SECTOR || sectors.len() >= fat.len() {
            return Err(damaged());
        }
        sectors.push(next);
        next = *fat.get(next as usize).ok_or_else(damaged)?;
    }
    Ok(sectors)
}

impl<'a> CompoundFile<'a> {
    pub fn open(bytes: &'a [u8], budget: &mut Budget) -> Parse<Self> {
        let mut header = Bytes::little(bytes);
        if header.take(8)? != SIGNATURE {
            return Err(damaged());
        }
        header.skip(18)?;
        let major = header.u16()?;
        let order = header.u16()?;
        let shift = header.u16()?;
        let mini_shift = header.u16()?;
        if order != 0xfffe || mini_shift != 6 || !matches!((major, shift), (3, 9) | (4, 12)) {
            return Err(Stop::unsupported("unsupported compound file version"));
        }
        header.skip(14)?;
        let directory_start = header.u32()?;
        header.skip(4)?;
        let mini_cutoff = u64::from(header.u32()?);
        let mini_fat_start = header.u32()?;
        header.skip(4)?;
        let mut next_table = header.u32()?;
        header.skip(4)?;
        let sector = 1usize << shift;
        let mut fat_sectors: Vec<u32> = words(header.take(HEADER_BYTES - 76)?).collect();
        let most = bytes.len() / sector + 1;
        let mut tables = 0;
        while next_table < LAST_SECTOR {
            tables += 1;
            if tables > most {
                return Err(damaged());
            }
            let table: Vec<u32> = words(sector_at(bytes, sector, next_table)?).collect();
            fat_sectors.extend(&table[..table.len() - 1]);
            next_table = table[table.len() - 1];
        }
        let mut fat = Vec::new();
        for index in fat_sectors.into_iter().filter(|index| *index < LAST_SECTOR) {
            if fat.len() / (sector / 4) > most {
                return Err(damaged());
            }
            fat.extend(words(sector_at(bytes, sector, index)?));
            budget.check_time()?;
        }
        let mut file = Self {
            bytes,
            sector,
            fat,
            mini_fat: Vec::new(),
            mini_stream: Vec::new(),
            mini_cutoff,
            root_class: String::new(),
            entries: Vec::new(),
        };
        let directory = file.collect(directory_start, u64::MAX, budget)?;
        if mini_fat_start < LAST_SECTOR {
            file.mini_fat = words(&file.collect(mini_fat_start, u64::MAX, budget)?).collect();
        }
        file.read_directory(&directory, budget)?;
        Ok(file)
    }

    fn collect(&self, start: u32, size: u64, budget: &mut Budget) -> Parse<Vec<u8>> {
        let sectors = chain(&self.fat, start)?;
        let whole = sectors.len() * self.sector;
        let size = usize::try_from(size).map_or(whole, |size| size.min(whole));
        if size as u64 > budget.limits.member_bytes {
            return Err(Stop::limit(
                "a compound file stream exceeds the member limit",
            ));
        }
        let mut output = Vec::with_capacity(whole);
        for index in sectors {
            output.extend_from_slice(sector_at(self.bytes, self.sector, index)?);
        }
        output.truncate(size);
        budget.check_time()?;
        Ok(output)
    }

    fn read_directory(&mut self, directory: &[u8], budget: &mut Budget) -> Parse<()> {
        let records: Vec<&[u8]> = directory.chunks_exact(ENTRY_BYTES).collect();
        if records.len() > budget.limits.nodes {
            return Err(Stop::limit("the compound file has too many entries"));
        }
        let root = records.first().filter(|entry| entry[66] == 5);
        let root = root.ok_or_else(damaged)?;
        self.root_class = class_id(&root[80..96]);
        let field = |entry: &[u8], at| Bytes::little(entry).at(at).u32();
        let start = field(root, 116)?;
        if start < LAST_SECTOR {
            let size = u64::from(field(root, 120)?);
            self.mini_stream = self.collect(start, size, budget)?;
        }
        let mut seen = HashSet::new();
        let mut pending = vec![(field(root, 76)?, String::new(), 1usize)];
        while let Some((index, parent, depth)) = pending.pop() {
            if index == NO_ENTRY {
                continue;
            }
            let entry = records.get(index as usize).ok_or_else(damaged)?;
            if index == 0 || !seen.insert(index) {
                return Err(damaged());
            }
            if depth > budget.limits.nesting {
                return Err(Stop::limit("the compound file is nested too deeply"));
            }
            let storage = match entry[66] {
                1 => true,
                2 => false,
                _ => return Err(damaged()),
            };
            let path = parent.clone() + &entry_name(entry)?;
            pending.push((field(entry, 72)?, parent.clone(), depth));
            pending.push((field(entry, 68)?, parent, depth));
            if storage {
                pending.push((field(entry, 76)?, format!("{path}/"), depth + 1));
            }
            let mut size = Bytes::little(entry).at(120).u64()?;
            if self.sector == HEADER_BYTES {
                size &= u64::from(u32::MAX);
            }
            self.entries.push(Stream {
                path,
                storage,
                size,
                start: field(entry, 116)?,
            });
        }
        self.entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(())
    }

    pub fn read(&self, stream: &Stream, budget: &mut Budget) -> Parse<Vec<u8>> {
        if stream.storage {
            return Err(Stop::invalid("a storage has no stream data"));
        }
        if stream.size == 0 {
            return Ok(Vec::new());
        }
        let output = if stream.size >= self.mini_cutoff {
            self.collect(stream.start, stream.size, budget)?
        } else {
            let mut output = Vec::new();
            for index in chain(&self.mini_fat, stream.start)? {
                let start = index as usize * MINI_SECTOR;
                let sector = self.mini_stream.get(start..start + MINI_SECTOR);
                output.extend_from_slice(sector.ok_or_else(damaged)?);
            }
            output.truncate(stream.size as usize);
            output
        };
        if output.len() as u64 != stream.size {
            return Err(damaged());
        }
        Ok(output)
    }
}

fn entry_name(entry: &[u8]) -> Parse<String> {
    let length = usize::from(u16::from_le_bytes([entry[64], entry[65]]));
    if !(4..=64).contains(&length) || length % 2 != 0 {
        return Err(damaged());
    }
    let unit = |pair: &[u8]| u16::from_le_bytes([pair[0], pair[1]]);
    let units: Vec<u16> = entry[..length - 2].chunks_exact(2).map(unit).collect();
    Ok(String::from_utf16_lossy(&units).replace('/', "\u{fffd}"))
}

fn class_id(raw: &[u8]) -> String {
    let hex = |bytes: &mut dyn Iterator<Item = &u8>| -> String {
        bytes.map(|byte| format!("{byte:02x}")).collect()
    };
    [
        hex(&mut raw[..4].iter().rev()),
        hex(&mut raw[4..6].iter().rev()),
        hex(&mut raw[6..8].iter().rev()),
        hex(&mut raw[8..10].iter()),
        hex(&mut raw[10..].iter()),
    ]
    .join("-")
}
