//! Separate numbered references such as `#120` from the text around them.

use super::recipe::Segment;
use super::MAX_UNPACKED_BYTES;
use crate::mesh::bits::{decode_varint, encode_varint, zigzag_decode_i64, zigzag_encode_i64};

/// Stands for one reference in the text. Input that already contains it is declined.
const MARK: u8 = 1;
const MAX_DIGITS: usize = 18;
/// Longest text that one reference can expand to, including `#`.
const MAX_EXPANSION: u64 = MAX_DIGITS as u64 + 1;
const BLOCK_BYTES: usize = 4 * 1024 * 1024;
/// Text and references are held in memory while a file is planned.
const MAX_FILE_BYTES: usize = 512 * 1024 * 1024;

/// Text with every reference replaced, and the numbers it lost.
pub(super) struct References {
    pub segments: Vec<Segment>,
    pub text: Vec<u8>,
    pub numbers: Vec<u8>,
}

/// Separate a whole file in blocks that can be rebuilt independently.
pub(super) fn separate(bytes: &[u8]) -> Option<References> {
    if bytes.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut out = References {
        segments: Vec::new(),
        text: Vec::with_capacity(bytes.len()),
        numbers: Vec::new(),
    };
    let mut current = 0;
    let mut rest = bytes;
    while !rest.is_empty() {
        let end = rest.get(BLOCK_BYTES..).map_or(rest.len(), |later| {
            let line = later.iter().position(|&byte| byte == b'\n');
            line.map_or(rest.len(), |at| BLOCK_BYTES + at + 1)
        });
        let (block, later) = rest.split_at(end);
        let (base, text, numbers) = (current, out.text.len(), out.numbers.len());
        current = split(block, base, &mut out.text, &mut out.numbers)?;
        let (base, len) = (base as u64, block.len() as u64);
        let text = (out.text.len() - text) as u64;
        let numbers = (out.numbers.len() - numbers) as u64;
        if !plausible(base, text, numbers, len) {
            return None;
        }
        out.segments.push(Segment::References {
            base,
            text,
            numbers,
            len,
        });
        rest = later;
    }
    (!out.numbers.is_empty()).then_some(out)
}

/// Length of the digits that follow `#`, or zero when they are not a canonical number.
fn digits(after: &[u8]) -> usize {
    if after.first().is_none_or(|&first| first == b'0') {
        return 0;
    }
    let count = after.iter().take_while(|byte| byte.is_ascii_digit());
    match count.take(MAX_DIGITS + 1).count() {
        len if len <= MAX_DIGITS => len,
        _ => 0,
    }
}

/// Whether a reference followed by `after` names the entity being defined.
fn defines(after: &[u8]) -> bool {
    after.iter().find(|&&byte| byte != b' ') == Some(&b'=')
}

/// Append one block, returning the number of the last entity it defines.
fn split(block: &[u8], base: i64, text: &mut Vec<u8>, numbers: &mut Vec<u8>) -> Option<i64> {
    let mut current = base;
    let mut at = 0;
    while let Some(&byte) = block.get(at) {
        if byte == MARK {
            return None;
        }
        at += 1;
        let count = if byte == b'#' {
            digits(&block[at..])
        } else {
            0
        };
        if count == 0 {
            text.push(byte);
            continue;
        }
        let number = block[at..at + count]
            .iter()
            .fold(0, |number, digit| number * 10 + i64::from(digit - b'0'));
        at += count;
        text.push(MARK);
        let offset = if defines(&block[at..]) {
            let step = number - current;
            current = number;
            step
        } else {
            current - number
        };
        encode_varint(zigzag_encode_i64(offset), numbers);
    }
    Some(current)
}

/// Whether a block of these sizes could expand to `len` bytes.
pub(super) fn plausible(base: u64, text: u64, numbers: u64, len: u64) -> bool {
    base < 10u64.pow(MAX_DIGITS as u32)
        && numbers <= MAX_UNPACKED_BYTES
        && len <= MAX_UNPACKED_BYTES
        && (text..=text.saturating_mul(MAX_EXPANSION)).contains(&len)
}

/// Rebuild one block of exactly `len` bytes, or `None` if these inputs cannot produce it.
pub(super) fn join(text: &[u8], numbers: &[u8], base: u64, len: usize) -> Option<Vec<u8>> {
    let mut current = i64::try_from(base).ok()?;
    let mut out = Vec::with_capacity(len);
    let mut at = 0;
    let mut rest = text;
    while let Some(next) = rest.iter().position(|&byte| byte == MARK) {
        out.extend_from_slice(&rest[..next]);
        rest = &rest[next + 1..];
        let offset = zigzag_decode_i64(decode_varint(numbers, &mut at).ok()?);
        let number = if defines(rest) {
            current = current.checked_add(offset)?;
            current
        } else {
            current.checked_sub(offset)?
        };
        if !(1..10i64.pow(MAX_DIGITS as u32)).contains(&number) {
            return None;
        }
        push_number(number as u64, &mut out);
        if out.len() > len {
            return None;
        }
    }
    out.extend_from_slice(rest);
    (at == numbers.len() && out.len() == len).then_some(out)
}

fn push_number(mut number: u64, out: &mut Vec<u8>) {
    let mut buffer = [0; MAX_DIGITS + 1];
    let mut start = buffer.len();
    while number > 0 {
        start -= 1;
        buffer[start] = b'0' + (number % 10) as u8;
        number /= 10;
    }
    start -= 1;
    buffer[start] = b'#';
    out.extend_from_slice(&buffer[start..]);
}
