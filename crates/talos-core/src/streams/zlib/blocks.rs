//! Block boundaries, the choice of block type, and the bits of each block.

use super::trees::{
    build, describe, fixed_distances, fixed_literals, Codes, DISTANCES, LITERALS, ORDER,
};
use super::MIN_MATCH;

const END: usize = 256;
const FIRST_LENGTH: usize = END + 1;
const MAX_CODE_BITS: usize = 15;
const MAX_LENGTH_CODE_BITS: usize = 7;
/// Bits that one match can take: two codes and their extra bits.
const MATCH_BITS: u32 = 48;
/// Room for the code lengths of a block, and for the bytes around it.
const HEADER_BYTES: usize = 512;

/// Code, extra bits and first value of every length, less the shortest.
const LENGTH_CODES: [(u8, u8, u8); 256] = {
    let mut table = [(0, 0, 0); 256];
    let mut length = 0usize;
    while length < 256 {
        let extra = if length < 8 { 0 } else { length.ilog2() - 2 };
        let code = (extra << 2) as usize + (length >> extra);
        let first = (length >> extra) << extra;
        table[length] = (code as u8, extra as u8, first as u8);
        length += 1;
    }
    table[255] = (28, 0, 255);
    table
};

/// Code, extra bits and first value of a distance, less one.
#[inline]
fn distance_code(distance: u32) -> (usize, u32, u32) {
    if distance < 4 {
        return (distance as usize, 0, distance);
    }
    let extra = distance.ilog2() - 1;
    let code = 2 * extra + (distance >> extra);
    (code as usize, extra, (distance >> extra) << extra)
}

fn literal_extra(symbol: usize) -> u64 {
    match symbol {
        265..=284 => (symbol as u64 - 261) / 4,
        _ => 0,
    }
}

fn distance_extra(symbol: usize) -> u64 {
    (symbol as u64 / 2).saturating_sub(1)
}

/// A bit writer whose buffer always has room for the block being written.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    len: usize,
    word: u64,
    count: u32,
}

impl Bits {
    fn reserve(&mut self, more: usize) {
        if self.out.len() < self.len + more {
            self.out.resize(self.len + more, 0);
        }
    }

    /// Write whole bytes, leaving fewer than eight bits.
    #[inline(always)]
    fn spill(&mut self) {
        self.out[self.len..][..8].copy_from_slice(&self.word.to_le_bytes());
        let whole = self.count / 8;
        self.len += whole as usize;
        self.word = self.word.checked_shr(8 * whole).unwrap_or(0);
        self.count %= 8;
    }

    #[inline(always)]
    fn put(&mut self, value: u64, count: u32) {
        if self.count + count > 63 {
            self.spill();
        }
        self.word |= value << self.count;
        self.count += count;
    }

    fn align(&mut self) {
        self.count = self.count.next_multiple_of(8);
        self.spill();
    }

    fn copy(&mut self, bytes: &[u8]) {
        self.out[self.len..][..bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

pub(super) struct Blocks<'a, F> {
    raw: &'a [u8],
    accept: F,
    /// Literals as their value, matches as the distance above eight bits of length.
    symbols: Vec<u32>,
    most: usize,
    literals: [u16; LITERALS],
    distances: [u16; DISTANCES],
    start: usize,
    bits: Bits,
    fixed: (Codes<LITERALS>, Codes<DISTANCES>),
}

impl<'a, F: FnMut(&[u8]) -> bool> Blocks<'a, F> {
    pub fn new(raw: &'a [u8], memory: u8, accept: F) -> Self {
        let most = (1 << (memory + 6)) - 1;
        Self {
            raw,
            accept,
            symbols: Vec::with_capacity(most.min(raw.len())),
            most,
            literals: [0; LITERALS],
            distances: [0; DISTANCES],
            start: 0,
            bits: Bits::default(),
            fixed: (fixed_literals(), fixed_distances()),
        }
    }

    /// Add a byte. Returns whether the block is full.
    #[inline]
    pub fn literal(&mut self, byte: u8) -> bool {
        self.symbols.push(u32::from(byte));
        self.literals[usize::from(byte)] += 1;
        self.symbols.len() == self.most
    }

    /// Add a match. Returns whether the block is full.
    #[inline]
    pub fn pair(&mut self, distance: usize, len: usize) -> bool {
        let length = (len - MIN_MATCH) as u8;
        self.symbols
            .push((distance as u32) << 8 | u32::from(length));
        self.literals[FIRST_LENGTH + usize::from(LENGTH_CODES[usize::from(length)].0)] += 1;
        self.distances[distance_code(distance as u32 - 1).0] += 1;
        self.symbols.len() == self.most
    }

    /// Write the block that ends at `end`. `base` is where zlib's window starts.
    pub fn flush(&mut self, end: usize, base: usize, last: bool) -> bool {
        self.literals[END] = 1;
        let literals = build(&self.literals, MAX_CODE_BITS);
        let distances = build(&self.distances, MAX_CODE_BITS);
        let mut lengths = [0u16; ORDER.len()];
        let trees = [
            &literals.lens[..=literals.last],
            &distances.lens[..=distances.last],
        ];
        for tree in trees {
            describe(tree, |symbol, _, _| lengths[symbol] += 1);
        }
        let mut described = 0;
        let codes = build(&lengths, MAX_LENGTH_CODE_BITS);
        for (symbol, count) in lengths.iter().enumerate() {
            let extra = [2, 3, 7].get(symbol.wrapping_sub(16)).unwrap_or(&0);
            described += u64::from(*count) * (u64::from(codes.lens[symbol]) + extra);
        }
        let used = ORDER
            .iter()
            .rposition(|&symbol| codes.lens[symbol] != 0)
            .map_or(4, |at| (at + 1).max(4));

        let dynamic = self.size(&literals, &distances) + described + 3 * used as u64 + 14;
        let fixed = self.size(&self.fixed.0, &self.fixed.1);
        let [dynamic, fixed] = [dynamic, fixed].map(|bits| (bits + 3).div_ceil(8));
        let stored = &self.raw[self.start..end];
        let largest = self.symbols.len() * (MATCH_BITS as usize / 8);
        self.bits
            .reserve(largest.max(stored.len().min(largest)) + HEADER_BYTES);
        if self.start >= base && stored.len() as u64 + 4 <= fixed.min(dynamic) {
            self.bits.put(u64::from(last), 3);
            self.bits.align();
            let len = stored.len() as u16;
            self.bits.copy(&len.to_le_bytes());
            self.bits.copy(&(!len).to_le_bytes());
            self.bits.copy(stored);
        } else if fixed <= dynamic {
            self.bits.put(2 | u64::from(last), 3);
            write(&mut self.bits, &self.symbols, &self.fixed.0, &self.fixed.1);
        } else {
            self.bits.put(4 | u64::from(last), 3);
            self.bits.put(literals.last as u64 - 256, 5);
            self.bits.put(distances.last as u64, 5);
            self.bits.put(used as u64 - 4, 4);
            for &symbol in &ORDER[..used] {
                self.bits.put(u64::from(codes.lens[symbol]), 3);
            }
            for tree in trees {
                describe(tree, |symbol, value, width| {
                    let len = u32::from(codes.lens[symbol]);
                    let bits = u64::from(codes.codes[symbol]) | u64::from(value) << len;
                    self.bits.put(bits, len + width);
                });
            }
            write(&mut self.bits, &self.symbols, &literals, &distances);
        }
        self.symbols.clear();
        self.literals = [0; LITERALS];
        self.distances = [0; DISTANCES];
        self.start = end;
        if last {
            self.bits.align();
        } else {
            self.bits.spill();
        }
        let accepted = (self.accept)(&self.bits.out[..self.bits.len]);
        self.bits.len = 0;
        accepted
    }

    /// Bits of the block's symbols in these codes.
    fn size(&self, literals: &Codes<LITERALS>, distances: &Codes<DISTANCES>) -> u64 {
        let total = |counts: &[u16], lens: &[u8], extra: fn(usize) -> u64| -> u64 {
            let symbols = counts.iter().zip(lens).enumerate();
            symbols
                .map(|(i, (&count, &len))| u64::from(count) * (u64::from(len) + extra(i)))
                .sum()
        };
        total(&self.literals, &literals.lens, literal_extra)
            + total(&self.distances, &distances.lens, distance_extra)
    }
}

fn write(
    bits: &mut Bits,
    symbols: &[u32],
    literals: &Codes<LITERALS>,
    distances: &Codes<DISTANCES>,
) {
    let lengths: [(u32, u32); 256] = std::array::from_fn(|length| {
        let (code, extra, first) = LENGTH_CODES[length];
        let symbol = FIRST_LENGTH + usize::from(code);
        let len = u32::from(literals.lens[symbol]);
        let rest = length as u32 - u32::from(first);
        let value = u32::from(literals.codes[symbol]) | rest << len;
        (value, len + u32::from(extra))
    });
    for &symbol in symbols {
        let distance = symbol >> 8;
        if distance == 0 {
            let byte = symbol as usize & 255;
            bits.put(
                u64::from(literals.codes[byte]),
                u32::from(literals.lens[byte]),
            );
            continue;
        }
        if bits.count > 64 - MATCH_BITS {
            bits.spill();
        }
        let (value, width) = lengths[symbol as usize & 255];
        bits.word |= u64::from(value) << bits.count;
        bits.count += width;
        let (code, extra, first) = distance_code(distance - 1);
        let len = u32::from(distances.lens[code]);
        let value = u64::from(distances.codes[code]) | u64::from(distance - 1 - first) << len;
        bits.word |= value << bits.count;
        bits.count += len + extra;
    }
    bits.put(
        u64::from(literals.codes[END]),
        u32::from(literals.lens[END]),
    );
}
