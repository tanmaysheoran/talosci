use std::ops::Range;

use crate::formats::container::compression::deflate_exact;
use crate::formats::input::{find, Budget, Bytes, Parse, Stop};

pub const MARKER: &[u8] = b"\x14\x00\x06\x00\x08\x00";
const MARKER_OFFSET: usize = 4;
const MAX_NAME: usize = 1_024;

/// One verified stream from the block container used by newer SOLIDWORKS files.
pub struct Block {
    pub name: String,
    pub size: u64,
    start: usize,
    compressed: usize,
    checksum: u32,
}

/// Locate block headers and undo the rotation applied to their names.
///
/// `accept` decides whether a decoded name belongs to a SOLIDWORKS document.
pub fn scan(bytes: &[u8], accept: fn(&str) -> bool, budget: &Budget) -> Parse<Vec<Block>> {
    let mut blocks = Vec::new();
    let mut rotation = None;
    let mut at = 0;
    while let Some(offset) = find(&bytes[at..], MARKER) {
        let marker = at + offset;
        at = marker + MARKER.len();
        budget.check_time()?;
        let Some((mut block, raw)) = header(bytes, marker) else {
            continue;
        };
        let choices = match rotation {
            Some(known) => known..known + 1,
            None => 0..8,
        };
        for turn in choices {
            let turned: Vec<u8> = raw.iter().map(|byte| byte.rotate_left(turn)).collect();
            let Ok(name) = String::from_utf8(turned) else {
                continue;
            };
            if name.chars().any(char::is_control) || (rotation.is_none() && !accept(&name)) {
                continue;
            }
            rotation = Some(turn);
            block.name = name;
            if blocks.len() == budget.limits.archive_entries {
                return Err(Stop::limit("the SOLIDWORKS file has too many streams"));
            }
            at = block.start + block.compressed;
            blocks.push(block);
            break;
        }
    }
    Ok(blocks)
}

impl Block {
    /// The compressed stream inside the original file.
    pub fn payload(&self) -> Range<usize> {
        self.start..self.start + self.compressed
    }
}

fn header(bytes: &[u8], marker: usize) -> Option<(Block, &[u8])> {
    let start = marker.checked_sub(MARKER_OFFSET)?;
    let mut input = Bytes::little(bytes).at(start + 14);
    let checksum = input.u32().ok()?;
    let compressed = input.size(4).ok()?;
    let size = input.uint(4).ok()?;
    let length = input.size(4).ok()?;
    if length == 0 || length > MAX_NAME {
        return None;
    }
    let name = input.take(length).ok()?;
    let start = input.position();
    input.skip(compressed).ok()?;
    let block = Block {
        name: String::new(),
        size,
        start,
        compressed,
        checksum,
    };
    Some((block, name))
}

pub fn read(bytes: &[u8], block: &Block, budget: &mut Budget) -> Parse<Vec<u8>> {
    let packed = &bytes[block.payload()];
    deflate_exact(packed, block.size, Some(block.checksum), budget)
}
