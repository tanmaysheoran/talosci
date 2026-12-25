use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;

pub fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    ChaCha8Rng::seed_from_u64(seed).fill_bytes(&mut bytes);
    bytes
}

/// A stored-member archive. `time` changes every local and central header.
pub fn zip(members: &[(String, Vec<u8>)], time: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in members {
        let offset = out.len() as u32;
        let mut shared = Vec::new();
        shared.extend(20u16.to_le_bytes());
        shared.extend([0; 4]);
        shared.extend(time.to_le_bytes());
        shared.extend(0x5a21u16.to_le_bytes());
        shared.extend((data.len() as u32 ^ 0x5bd1_e995).to_le_bytes());
        shared.extend((data.len() as u32).to_le_bytes());
        shared.extend((data.len() as u32).to_le_bytes());
        shared.extend((name.len() as u16).to_le_bytes());
        shared.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&shared);
        out.extend(name.as_bytes());
        out.extend(data);
        central.extend(b"PK\x01\x02\x14\0");
        central.extend(&shared);
        central.extend([0; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    let count = members.len() as u16;
    out.extend(&central);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fn stored_deflate(data: &[u8]) -> Vec<u8> {
    let count = data.len().div_ceil(65_535).max(1);
    let mut out = Vec::with_capacity(data.len() + count * 5);
    for i in 0..count {
        let block = &data[i * 65_535..data.len().min((i + 1) * 65_535)];
        out.push(u8::from(i + 1 == count));
        out.extend((block.len() as u16).to_le_bytes());
        out.extend((!(block.len() as u16)).to_le_bytes());
        out.extend(block);
    }
    out
}

/// The block container of newer SOLIDWORKS releases, with names rotated by `turn` bits.
#[allow(dead_code)]
pub fn solidworks(blocks: &[(String, Vec<u8>)], turn: u32) -> Vec<u8> {
    let mut out = b"\xa2\x25\x75\x2e\0\0\0\x04".to_vec();
    for (name, data) in blocks {
        let packed = stored_deflate(data);
        out.extend(b"\x9a\x01\x02\x03\x14\x00\x06\x00\x08\x00\0\0\0\0");
        out.extend((data.len() as u32 ^ 0x5bd1_e995).to_le_bytes());
        out.extend((packed.len() as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.bytes().map(|byte| byte.rotate_right(turn)));
        out.extend(packed);
    }
    out
}

/// Large opaque parts followed by many small records, like a multi-part CAD project.
pub fn project(seeds: &[u64]) -> Vec<(String, Vec<u8>)> {
    let mut members: Vec<_> = seeds
        .iter()
        .map(|&seed| (format!("parts/body-{seed:04}.brp"), noise(seed, 40_000)))
        .collect();
    members.extend((0..100).map(|i| {
        (
            format!("Metadata/properties/feature-{i:05}.xml"),
            noise(9_000 + i, 60),
        )
    }));
    members
}

const FREE: u32 = 0xffff_ffff;
const END: u32 = 0xffff_fffe;

struct Table {
    sector: usize,
    data: Vec<u8>,
    fat: Vec<u32>,
}

impl Table {
    fn append(&mut self, bytes: &[u8]) -> u32 {
        if bytes.is_empty() {
            return END;
        }
        let first = self.fat.len() as u32;
        self.data.extend(bytes);
        self.data
            .resize(self.data.len().next_multiple_of(self.sector), 0);
        let last = (self.data.len() / self.sector) as u32 - 1;
        self.fat.extend(first + 1..=last);
        self.fat.push(END);
        first
    }
}

/// A compound file of major version 3 or 4. Streams under 4096 bytes use the mini stream.
pub fn compound(major: u16, streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let sector = if major == 3 { 512 } else { 4096 };
    let mut table = Table {
        sector,
        data: Vec::new(),
        fat: Vec::new(),
    };
    let (mut mini, mut mini_fat) = (Vec::new(), Vec::new());
    let mut entries = Vec::new();
    for (name, bytes) in streams {
        let start = if bytes.len() >= 4096 {
            table.append(bytes)
        } else {
            let first = mini_fat.len() as u32;
            mini.extend(bytes);
            mini.resize(mini.len().next_multiple_of(64), 0);
            mini_fat.extend(first + 1..(mini.len() / 64) as u32);
            mini_fat.push(END);
            first
        };
        entries.push(entry(name, 2, start, bytes.len()));
    }
    let mini_start = table.append(&mini);
    mini_fat.resize(mini_fat.len().next_multiple_of(sector / 4), FREE);
    let mini_fat: Vec<u8> = mini_fat.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mini_fat_start = table.append(&mini_fat);
    entries.insert(0, entry("Root Entry", 5, mini_start, mini.len()));
    while entries.len() % (sector / 128) != 0 {
        entries.push(entry("", 0, 0, 0));
    }
    let directory = table.append(&entries.concat());

    let per = sector / 4;
    let (mut fats, mut difats) = (0, 0);
    loop {
        let needed = (table.fat.len() + fats + difats).div_ceil(per);
        let chained = needed.saturating_sub(109).div_ceil(per - 1);
        if (needed, chained) == (fats, difats) {
            break;
        }
        (fats, difats) = (needed, chained);
    }
    let first_fat = table.fat.len() as u32;
    let first_difat = first_fat + fats as u32;
    table.fat.extend(vec![0xffff_fffd; fats]);
    table.fat.extend(vec![0xffff_fffc; difats]);
    table.fat.resize(fats * per, FREE);
    let mut listed: Vec<u32> = (first_fat..first_difat).collect();
    listed.resize(109 + difats * (per - 1), FREE);
    let words =
        |values: &[u32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
    table.data.extend(words(&table.fat));
    for (i, group) in listed[109..].chunks(per - 1).enumerate() {
        let last = i + 1 == difats;
        table.data.extend(words(group));
        let next = if last {
            END
        } else {
            first_difat + i as u32 + 1
        };
        table.data.extend(next.to_le_bytes());
    }

    let mut out = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    out.extend([0; 16]);
    for value in [0x3e, major, 0xfffe, if major == 3 { 9 } else { 12 }, 6] {
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 6]);
    out.extend(words(&[
        if major == 3 {
            0
        } else {
            (entries.len() / 32) as u32
        },
        fats as u32,
        directory,
        0,
        4096,
        mini_fat_start,
        (mini_fat.len() / sector) as u32,
        if difats == 0 { END } else { first_difat },
        difats as u32,
    ]));
    out.extend(words(&listed[..109]));
    out.resize(sector, 0);
    out.extend(table.data);
    out
}

fn entry(name: &str, kind: u8, start: u32, length: usize) -> Vec<u8> {
    let mut out: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let name_len = if name.is_empty() { 0 } else { out.len() + 2 };
    out.resize(64, 0);
    out.extend((name_len as u16).to_le_bytes());
    out.extend([kind, 1]);
    out.extend([0xff; 12]);
    out.resize(116, 0);
    out.extend(start.to_le_bytes());
    out.extend((length as u64).to_le_bytes());
    out
}
