use std::ops::Range;

use crate::formats::container::compression::{crc32, deflate_exact};
use crate::formats::container::inflate::inflate;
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
    while let Some(header) = next_header(bytes, &mut at, budget)? {
        let choices = match rotation {
            Some(known) => known..known + 1,
            None => 0..8,
        };
        for turn in choices {
            let Some(name) = header.name(turn) else {
                continue;
            };
            if rotation.is_none() && !accept(&name) {
                continue;
            }
            rotation = Some(turn);
            if blocks.len() == budget.limits.archive_entries {
                return Err(Stop::limit("the SOLIDWORKS file has too many streams"));
            }
            at = header.start + header.packed.len();
            blocks.push(Block {
                name,
                size: header.size,
                start: header.start,
                compressed: header.packed.len(),
                checksum: header.checksum,
            });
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

pub(crate) struct BlockHeader<'a> {
    raw_name: &'a [u8],
    packed: &'a [u8],
    start: usize,
    size: u64,
    checksum: u32,
}

impl BlockHeader<'_> {
    pub(crate) fn name(&self, rotation: u32) -> Option<String> {
        let bytes = self
            .raw_name
            .iter()
            .map(|b| b.rotate_left(rotation))
            .collect();
        let name = String::from_utf8(bytes).ok()?;
        (!name.chars().any(char::is_control)).then_some(name)
    }

    /// Verify a candidate before trusting its range, charging even failed attempts.
    pub(crate) fn read_verified(&self, budget: &mut Budget) -> Parse<Vec<u8>> {
        let packed = self.packed.len();
        let allowed = budget.allowance(packed as u64)?;
        let size = usize::try_from(self.size)
            .ok()
            .filter(|&size| size.max(packed) <= allowed)
            .ok_or_else(|| Stop::limit("a SOLIDWORKS block exceeds its inspection budget"))?;
        budget.consume(size.max(packed));
        let (data, used) = inflate(self.packed, size)?;
        if used != packed || data.len() != size || crc32(&data) != self.checksum {
            return Err(Stop::invalid(
                "a SOLIDWORKS block fails its integrity check",
            ));
        }
        Ok(data)
    }
}

/// Find the next plausible header without skipping its unverified payload.
pub(crate) fn next_header<'a>(
    bytes: &'a [u8],
    at: &mut usize,
    budget: &Budget,
) -> Parse<Option<BlockHeader<'a>>> {
    while let Some(offset) = find(&bytes[*at..], MARKER) {
        let marker = *at + offset;
        *at = marker + MARKER.len();
        budget.check_time()?;
        if let Some(header) = header(bytes, marker) {
            return Ok(Some(header));
        }
    }
    Ok(None)
}

fn header(bytes: &[u8], marker: usize) -> Option<BlockHeader<'_>> {
    let start = marker.checked_sub(MARKER_OFFSET)?;
    let mut input = Bytes::little(bytes).at(start + 14);
    let checksum = input.u32().ok()?;
    let compressed = input.size(4).ok()?;
    let size = input.uint(4).ok()?;
    let length = input.size(4).ok()?;
    if !(1..=MAX_NAME).contains(&length) {
        return None;
    }
    let raw_name = input.take(length).ok()?;
    let start = input.position();
    let packed = input.take(compressed).ok()?;
    Some(BlockHeader {
        raw_name,
        packed,
        start,
        size,
        checksum,
    })
}

pub fn read(bytes: &[u8], block: &Block, budget: &mut Budget) -> Parse<Vec<u8>> {
    let packed = &bytes[block.payload()];
    deflate_exact(packed, block.size, Some(block.checksum), budget)
}
