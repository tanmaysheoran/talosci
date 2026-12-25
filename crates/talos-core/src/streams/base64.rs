//! Find and rebuild binary data that a text file carries as standard Base64.

use std::ops::Range;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const OTHER: u8 = 0xff;
const VALUES: [u8; 256] = {
    let mut values = [OTHER; 256];
    let mut at = 0;
    while at < ALPHABET.len() {
        values[ALPHABET[at] as usize] = at as u8;
        at += 1;
    }
    values
};

/// Shorter runs of these characters are left as text.
const MIN_TEXT_BYTES: usize = 1024;

/// Length of the text that `raw` bytes encode to, including padding.
pub(super) fn encoded_len(raw: u64) -> u64 {
    raw.div_ceil(3) * 4
}

/// Runs in `span` that are long enough to be encoded data, including their padding.
pub(super) fn runs(bytes: &[u8], span: Range<usize>) -> Vec<Range<usize>> {
    let known = |&byte: &u8| VALUES[usize::from(byte)] != OTHER;
    let mut found = Vec::new();
    let mut from = span.start;
    let mut probe = span.start + MIN_TEXT_BYTES - 1;
    while probe < span.end {
        if !known(&bytes[probe]) {
            from = probe + 1;
            probe += MIN_TEXT_BYTES;
            continue;
        }
        let before = bytes[from..probe].iter().rev().take_while(|b| known(b));
        let start = probe - before.count();
        let after = bytes[probe..span.end].iter().take_while(|b| known(b));
        let mut end = probe + after.count();
        let text = &bytes[start..end];
        if text.len() >= MIN_TEXT_BYTES
            && text.iter().any(u8::is_ascii_lowercase)
            && text.iter().any(u8::is_ascii_uppercase)
        {
            let padding = bytes[end..span.end].iter().take(2);
            end += padding.take_while(|&&byte| byte == b'=').count();
            found.push(start..end);
        }
        from = end;
        probe = end + MIN_TEXT_BYTES - 1;
    }
    found
}

/// Decode text that encoding the result reproduces exactly.
pub(super) fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let padding = text.iter().rev().take_while(|&&byte| byte == b'=').count();
    if text.is_empty() || text.len() % 4 != 0 || padding > 2 {
        return None;
    }
    let mut raw = Vec::with_capacity(text.len() / 4 * 3);
    let (body, last) = text.split_at(text.len() - 4);
    for group in body.chunks_exact(4) {
        raw.extend_from_slice(&bits(group)?.to_be_bytes()[1..]);
    }
    let mut group = [b'A'; 4];
    group[..4 - padding].copy_from_slice(&last[..4 - padding]);
    let [_, value @ ..] = bits(&group)?.to_be_bytes();
    let (kept, unused) = value.split_at(3 - padding);
    raw.extend_from_slice(kept);
    unused.iter().all(|&byte| byte == 0).then_some(raw)
}

fn bits(group: &[u8]) -> Option<u32> {
    group.iter().try_fold(0, |bits, &byte| {
        let value = VALUES[usize::from(byte)];
        (value != OTHER).then_some(bits << 6 | u32::from(value))
    })
}

pub(super) fn encode(raw: &[u8]) -> Vec<u8> {
    let mut text = Vec::with_capacity(encoded_len(raw.len() as u64) as usize);
    for group in raw.chunks(3) {
        let mut value = [0; 4];
        value[1..=group.len()].copy_from_slice(group);
        let bits = u32::from_be_bytes(value);
        let letters = [18, 12, 6, 0].map(|shift| ALPHABET[(bits >> shift & 63) as usize]);
        text.extend_from_slice(&letters);
        let filled = text.len() - (3 - group.len());
        text[filled..].fill(b'=');
    }
    text
}
