//! A DEFLATE encoder that writes exactly the bytes stock zlib writes for one whole input.

mod blocks;
mod trees;

use blocks::Blocks;

const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const WINDOW: usize = 32 * 1024;
const MIN_LOOKAHEAD: usize = MAX_MATCH + MIN_MATCH + 1;
const MAX_DISTANCE: usize = WINDOW - MIN_LOOKAHEAD;
const TOO_FAR: usize = 4096;

/// zlib's tuning for one level.
struct Tuning {
    good: usize,
    lazy: usize,
    nice: usize,
    chain: usize,
}

const fn tuning(good: usize, lazy: usize, nice: usize, chain: usize) -> Tuning {
    Tuning {
        good,
        lazy,
        nice,
        chain,
    }
}

const LEVELS: [Tuning; 9] = [
    tuning(4, 4, 8, 4),
    tuning(4, 5, 16, 8),
    tuning(4, 6, 32, 32),
    tuning(4, 4, 16, 16),
    tuning(8, 16, 32, 32),
    tuning(8, 16, 128, 128),
    tuning(8, 32, 128, 256),
    tuning(32, 128, 258, 1024),
    tuning(32, 258, 258, 4096),
];
const LAST_FAST_LEVEL: u8 = 3;

/// Compress `raw`, passing finished bytes to `accept` until it refuses them.
pub(super) fn encode(raw: &[u8], level: u8, memory: u8, accept: impl FnMut(&[u8]) -> bool) -> bool {
    let tuning = &LEVELS[usize::from(level) - 1];
    let mut blocks = Blocks::new(raw, memory, accept);
    match (memory, level <= LAST_FAST_LEVEL) {
        (8, true) => Matcher::<{ 1 << 15 }>::new(raw, tuning).greedy(&mut blocks),
        (8, false) => Matcher::<{ 1 << 15 }>::new(raw, tuning).lazy(&mut blocks),
        (_, true) => Matcher::<{ 1 << 16 }>::new(raw, tuning).greedy(&mut blocks),
        (_, false) => Matcher::<{ 1 << 16 }>::new(raw, tuning).lazy(&mut blocks),
    }
}

struct Matcher<'a, const HASHES: usize> {
    raw: &'a [u8],
    tuning: &'a Tuning,
    /// Latest place per hash, and the one before each place. Places count from `base`; zero is none.
    head: Box<[u16; HASHES]>,
    previous: Box<[u16; WINDOW]>,
    /// Where zlib's sliding window starts, and where its input ends.
    base: usize,
    filled: usize,
}

#[derive(Clone, Copy)]
struct Match {
    start: usize,
    len: usize,
}

const NONE: Match = Match { start: 0, len: 2 };

fn zeroed<const N: usize>() -> Box<[u16; N]> {
    vec![0; N]
        .into_boxed_slice()
        .try_into()
        .expect("exact size")
}

const THREE_BYTES: u32 = 0x00ff_ffff;

#[inline(always)]
fn four(raw: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(raw[at..][..4].try_into().expect("four bytes"))
}

#[inline(always)]
fn eight(raw: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(raw[at..][..8].try_into().expect("eight bytes"))
}

/// Up to four bytes at `at`, padded with zeros past the end.
#[inline(always)]
fn word(raw: &[u8], at: usize) -> u32 {
    match raw.get(at..at + 4) {
        Some(bytes) => u32::from_le_bytes(bytes.try_into().expect("four bytes")),
        None => raw[at..]
            .iter()
            .rev()
            .fold(0, |word, &byte| word << 8 | u32::from(byte)),
    }
}

impl<'a, const HASHES: usize> Matcher<'a, HASHES> {
    fn new(raw: &'a [u8], tuning: &'a Tuning) -> Self {
        Self {
            raw,
            tuning,
            head: zeroed(),
            previous: zeroed(),
            base: 0,
            filled: raw.len().min(2 * WINDOW),
        }
    }

    /// Advance the window exactly when zlib would.
    #[inline(always)]
    fn refill(&mut self, at: usize) {
        if self.filled - at < MIN_LOOKAHEAD {
            self.slide(at);
        }
    }

    #[cold]
    fn slide(&mut self, at: usize) {
        if at - self.base >= WINDOW + MAX_DISTANCE {
            self.base += WINDOW;
            for place in self.head.iter_mut() {
                *place = place.saturating_sub(WINDOW as u16);
            }
            for place in self.previous.iter_mut() {
                *place = place.saturating_sub(WINDOW as u16);
            }
        }
        self.filled = self.raw.len().min(self.base + 2 * WINDOW);
    }

    /// Record `at` and return the previous place with the same hash.
    #[inline(always)]
    fn insert(&mut self, at: usize) -> usize {
        self.link(at, word(self.raw, at))
    }

    #[inline(always)]
    fn link(&mut self, at: usize, bytes: u32) -> usize {
        let shift = HASHES.ilog2().div_ceil(3);
        let [a, b, c] = [bytes & 255, bytes >> 8 & 255, bytes >> 16 & 255];
        let hash = (a << (2 * shift) ^ b << shift ^ c) as usize % HASHES;
        let place = at - self.base;
        let before = std::mem::replace(&mut self.head[hash], place as u16);
        self.previous[place % WINDOW] = before;
        usize::from(before)
    }

    #[inline(always)]
    fn reachable(&self, at: usize, candidate: usize) -> bool {
        candidate != 0 && at - self.base - candidate <= MAX_DISTANCE
    }

    /// The first longest match in the chain from `candidate` that is longer than `best`.
    #[inline(always)]
    fn search(&self, at: usize, mut candidate: usize, mut best: Match, mut chain: usize) -> Match {
        let window = &self.raw[self.base..self.filled];
        let at = at - self.base;
        let limit = at.saturating_sub(MAX_DISTANCE);
        let most = (window.len() - at).min(MAX_MATCH);
        let nice = self.tuning.nice.min(most);
        if best.len >= most {
            return best;
        }
        let mut offset = best.len.max(3) - 3;
        let mut mask = if best.len < 3 { THREE_BYTES } else { u32::MAX };
        let mut wanted = word(window, at + offset) & mask;
        loop {
            if four(window, candidate + offset) & mask == wanted {
                let len = common(&window[candidate..][..most], &window[at..][..most]);
                if len > best.len {
                    best = Match {
                        start: self.base + candidate,
                        len,
                    };
                    if len >= nice {
                        return best;
                    }
                    (offset, mask) = (len - 3, u32::MAX);
                    wanted = four(window, at + offset);
                }
            }
            candidate = usize::from(self.previous[candidate % WINDOW]);
            chain -= 1;
            if candidate <= limit || chain == 0 {
                return best;
            }
        }
    }

    /// What `search` finds at level 1, away from the end of the input. That level looks at four
    /// candidates and stops at the first that shares eight bytes, so the first eight bytes of
    /// each decide. Comparing all four costs less than guessing where the chain ends.
    /// Only candidates after the first must be nearer than the largest distance.
    #[inline(always)]
    fn search_four(&self, at: usize, first: usize) -> Match {
        let window = &self.raw[self.base..self.filled];
        let place = at - self.base;
        let limit = place.saturating_sub(MAX_DISTANCE);
        let wanted = eight(window, place);
        let mut candidate = first;
        let mut valid = true;
        let (mut start, mut same) = (0, 2);
        for _ in 0..4 {
            let different = eight(window, candidate) ^ wanted;
            let len = (different.trailing_zeros() / 8) as usize;
            let better = valid & (len > same);
            start = if better { candidate } else { start };
            same = if better { len } else { same };
            candidate = usize::from(self.previous[candidate % WINDOW]);
            valid &= candidate > limit;
        }
        if same == 8 {
            same += common(
                &window[start + 8..][..MAX_MATCH - 8],
                &window[place + 8..][..MAX_MATCH - 8],
            );
        }
        Match {
            start: self.base + start,
            len: same,
        }
    }

    /// Levels 1 to 3: take every match at once.
    fn greedy(&mut self, blocks: &mut Blocks<'a, impl FnMut(&[u8]) -> bool>) -> bool {
        let mut at = 0;
        let end = self.raw.len();
        while at < end {
            self.refill(at);
            let mut best = NONE;
            if end - at >= MIN_MATCH {
                let candidate = self.insert(at);
                if self.reachable(at, candidate) {
                    best = if self.tuning.chain == 4 && end - at >= MIN_LOOKAHEAD {
                        self.search_four(at, candidate)
                    } else {
                        self.search(at, candidate, best, self.tuning.chain)
                    };
                }
            }
            let full = if best.len >= MIN_MATCH {
                let from = at;
                at += best.len;
                if best.len <= self.tuning.lazy && end - at >= MIN_MATCH {
                    for inside in from + 1..at {
                        self.insert(inside);
                    }
                }
                blocks.pair(from - best.start, best.len)
            } else {
                at += 1;
                blocks.literal(self.raw[at - 1])
            };
            if full && !blocks.flush(at, self.base, false) {
                return false;
            }
        }
        self.refill(end);
        blocks.flush(end, self.base, true)
    }

    /// Levels 4 to 9: keep a match only if the next position has none longer.
    fn lazy(&mut self, blocks: &mut Blocks<'a, impl FnMut(&[u8]) -> bool>) -> bool {
        let mut at = 0;
        let end = self.raw.len();
        let mut current = NONE;
        let mut pending = false;
        while at < end {
            self.refill(at);
            let candidate = if end - at >= MIN_MATCH {
                self.insert(at)
            } else {
                0
            };
            let before = std::mem::replace(&mut current, NONE);
            if before.len < self.tuning.lazy && self.reachable(at, candidate) {
                let chain = if before.len >= self.tuning.good {
                    self.tuning.chain >> 2
                } else {
                    self.tuning.chain
                };
                current = self.search(at, candidate, before, chain);
                current.len = current.len.min(end - at);
                if current.len == MIN_MATCH && at - current.start > TOO_FAR {
                    current.len = 2;
                }
            }
            if before.len >= MIN_MATCH && current.len <= before.len {
                let from = at - 1;
                at = from + before.len;
                for inside in from + 2..at {
                    if inside + MIN_MATCH <= end {
                        self.insert(inside);
                    }
                }
                pending = false;
                current = NONE;
                if blocks.pair(from - before.start, before.len)
                    && !blocks.flush(at, self.base, false)
                {
                    return false;
                }
                continue;
            }
            if pending && blocks.literal(self.raw[at - 1]) && !blocks.flush(at, self.base, false) {
                return false;
            }
            pending = true;
            at += 1;
        }
        if pending {
            blocks.literal(self.raw[at - 1]);
        }
        self.refill(end);
        blocks.flush(end, self.base, true)
    }
}

/// Length of the common prefix of two slices of equal length.
#[inline(always)]
fn common(a: &[u8], b: &[u8]) -> usize {
    let (mut words, mut others) = (a.chunks_exact(8), b.chunks_exact(8));
    let mut same = 0;
    for (x, y) in words.by_ref().zip(others.by_ref()) {
        let [x, y] = [x, y].map(|x| u64::from_le_bytes(x.try_into().expect("eight bytes")));
        if x != y {
            return same + ((x ^ y).trailing_zeros() / 8) as usize;
        }
        same += 8;
    }
    let tail = words.remainder().iter().zip(others.remainder());
    same + tail.take_while(|(x, y)| x == y).count()
}
