//! Huffman trees with zlib's exact tie-breaking and length limits.

pub(super) const LITERALS: usize = 286;
pub(super) const DISTANCES: usize = 30;
const LENGTHS: usize = 19;
const NODES: usize = 2 * LITERALS + 1;
const MAX_BITS: usize = 15;
/// The order in which code length codes are written.
pub(super) const ORDER: [usize; LENGTHS] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Codes for `N` symbols, bit-reversed so that they can be written from the low end.
pub(super) struct Codes<const N: usize> {
    pub lens: [u8; N],
    pub codes: [u16; N],
    /// Highest symbol that has a code.
    pub last: usize,
}

struct Heap<'a> {
    items: [u16; NODES],
    len: usize,
    counts: &'a mut [u16; NODES],
    depths: [u8; NODES],
}

impl Heap<'_> {
    fn before(&self, a: u16, b: u16) -> bool {
        let key = |n: u16| (self.counts[usize::from(n)], self.depths[usize::from(n)]);
        key(a) <= key(b)
    }

    fn sift(&mut self, mut slot: usize) {
        let item = self.items[slot];
        let mut child = 2 * slot;
        while child <= self.len {
            if child < self.len && self.before(self.items[child + 1], self.items[child]) {
                child += 1;
            }
            if self.before(item, self.items[child]) {
                break;
            }
            self.items[slot] = self.items[child];
            slot = child;
            child *= 2;
        }
        self.items[slot] = item;
    }

    fn pop(&mut self) -> u16 {
        let least = self.items[1];
        self.items[1] = self.items[self.len];
        self.len -= 1;
        self.sift(1);
        least
    }
}

/// Build codes no longer than `limit` bits from symbol counts.
pub(super) fn build<const N: usize>(symbols: &[u16; N], limit: usize) -> Codes<N> {
    let mut counts = [0; NODES];
    counts[..N].copy_from_slice(symbols);
    let mut heap = Heap {
        items: [0; NODES],
        len: 0,
        counts: &mut counts,
        depths: [0; NODES],
    };
    let mut last = None;
    for (symbol, _) in symbols.iter().enumerate().filter(|(_, count)| **count > 0) {
        heap.len += 1;
        heap.items[heap.len] = symbol as u16;
        last = Some(symbol);
    }
    while heap.len < 2 {
        let symbol = match last {
            None => 0,
            Some(symbol) if symbol < 2 => symbol + 1,
            Some(_) => 0,
        };
        last = Some(last.map_or(symbol, |last| last.max(symbol)));
        heap.len += 1;
        heap.items[heap.len] = symbol as u16;
        heap.counts[symbol] = 1;
    }
    let last = last.unwrap_or(0);
    for slot in (1..=heap.len / 2).rev() {
        heap.sift(slot);
    }

    let mut sorted = [0u16; NODES];
    let mut front = NODES;
    let mut parents = [0u16; NODES];
    let mut node = N;
    loop {
        let least = heap.pop();
        let next = heap.items[1];
        sorted[front - 1] = least;
        sorted[front - 2] = next;
        front -= 2;
        let (a, b) = (usize::from(least), usize::from(next));
        heap.counts[node] = heap.counts[a].wrapping_add(heap.counts[b]);
        heap.depths[node] = heap.depths[a].max(heap.depths[b]) + 1;
        parents[a] = node as u16;
        parents[b] = node as u16;
        heap.items[1] = node as u16;
        node += 1;
        heap.sift(1);
        if heap.len < 2 {
            break;
        }
    }
    front -= 1;
    sorted[front] = heap.items[1];
    limit_lengths(&sorted[front..], &parents, last, limit)
}

/// Assign lengths from the root down, then shorten the ones over `limit` as zlib does.
fn limit_lengths<const N: usize>(
    sorted: &[u16],
    parents: &[u16; NODES],
    last: usize,
    limit: usize,
) -> Codes<N> {
    let mut depths = [0u8; NODES];
    let mut lens = [0u8; N];
    let mut per_length = [0u16; MAX_BITS + 1];
    let mut overflow = 0i32;
    for &node in &sorted[1..] {
        let node = usize::from(node);
        let mut bits = usize::from(depths[usize::from(parents[node])]) + 1;
        if bits > limit {
            bits = limit;
            overflow += 1;
        }
        depths[node] = bits as u8;
        if node <= last {
            per_length[bits] += 1;
            lens[node] = bits as u8;
        }
    }
    if overflow > 0 {
        while overflow > 0 {
            let mut bits = limit - 1;
            while per_length[bits] == 0 {
                bits -= 1;
            }
            per_length[bits] -= 1;
            per_length[bits + 1] += 2;
            per_length[limit] -= 1;
            overflow -= 2;
        }
        let mut leaves = sorted.iter().rev().map(|&n| usize::from(n));
        for bits in (1..=limit).rev() {
            let wanted = usize::from(per_length[bits]);
            for leaf in leaves.by_ref().filter(|&n| n <= last).take(wanted) {
                lens[leaf] = bits as u8;
            }
        }
    }
    Codes {
        lens,
        codes: codes(&lens, &per_length),
        last,
    }
}

fn codes<const N: usize>(lens: &[u8; N], per_length: &[u16; MAX_BITS + 1]) -> [u16; N] {
    let mut next = [0u16; MAX_BITS + 1];
    let mut code = 0u16;
    for bits in 1..=MAX_BITS {
        code = code.wrapping_add(per_length[bits - 1]) << 1;
        next[bits] = code;
    }
    lens.map(|len| {
        if len == 0 {
            return 0;
        }
        let code = &mut next[usize::from(len)];
        *code += 1;
        (*code - 1).reverse_bits() >> (16 - u32::from(len))
    })
}

/// The fixed literal and length code of the format, without its two unused symbols.
pub(super) fn fixed_literals() -> Codes<LITERALS> {
    let mut lens = [0; LITERALS + 2];
    for (symbol, len) in lens.iter_mut().enumerate() {
        *len = match symbol {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let mut per_length = [0; MAX_BITS + 1];
    (per_length[7], per_length[8], per_length[9]) = (24, 152, 112);
    let codes = codes(&lens, &per_length);
    Codes {
        lens: std::array::from_fn(|i| lens[i]),
        codes: std::array::from_fn(|i| codes[i]),
        last: LITERALS - 1,
    }
}

pub(super) fn fixed_distances() -> Codes<DISTANCES> {
    Codes {
        lens: [5; DISTANCES],
        codes: std::array::from_fn(|i| (i as u16).reverse_bits() >> 11),
        last: DISTANCES - 1,
    }
}

/// Run-length coded lengths of one tree: a symbol, then the value and width of its extra bits.
pub(super) fn describe(lens: &[u8], mut emit: impl FnMut(usize, u16, u32)) {
    let mut before = None;
    let mut rest = lens;
    while let Some(&len) = rest.first() {
        let most = match (len, before) {
            (0, _) => 138,
            (_, Some(before)) if before == len => 6,
            _ => 7,
        };
        let count = rest.iter().take(most).take_while(|&&l| l == len).count();
        rest = &rest[count..];
        let fresh = len != 0 && before != Some(len);
        let least = if fresh { 4 } else { 3 };
        if count < least {
            (0..count).for_each(|_| emit(usize::from(len), 0, 0));
        } else if len != 0 {
            if fresh {
                emit(usize::from(len), 0, 0);
            }
            emit(16, (count - 3 - usize::from(fresh)) as u16, 2);
        } else if count <= 10 {
            emit(17, (count - 3) as u16, 3);
        } else {
            emit(18, (count - 11) as u16, 7);
        }
        before = Some(len);
    }
}
