use std::mem::{size_of, MaybeUninit};

use libz_sys as z;

use super::*;

/// Compress with the real zlib, in one call.
fn reference(raw: &[u8], profile: u8) -> Vec<u8> {
    let (level, memory) = (
        i32::from(profile & 15),
        if profile & 16 == 0 { 8 } else { 9 },
    );
    let mut out = vec![0; raw.len() + raw.len() / 8 + 256];
    let mut stream = MaybeUninit::<z::z_stream>::zeroed();
    let len = unsafe {
        let started = z::deflateInit2_(
            stream.as_mut_ptr(),
            level,
            z::Z_DEFLATED,
            -15,
            memory,
            z::Z_DEFAULT_STRATEGY,
            z::zlibVersion(),
            size_of::<z::z_stream>() as i32,
        );
        assert_eq!(started, z::Z_OK);
        let stream = stream.assume_init_mut();
        stream.next_in = raw.as_ptr().cast_mut();
        stream.avail_in = raw.len() as u32;
        stream.next_out = out.as_mut_ptr();
        stream.avail_out = out.len() as u32;
        assert_eq!(z::deflate(stream, z::Z_FINISH), z::Z_STREAM_END);
        let len = out.len() - stream.avail_out as usize;
        z::deflateEnd(stream);
        len
    };
    out.truncate(len);
    out
}

fn assert_matches_zlib(raw: &[u8]) {
    for profile in Profile::all().map(Profile::to_byte) {
        let ours = pack(raw, profile);
        let theirs = reference(raw, profile);
        let same = ours.iter().zip(&theirs).take_while(|(a, b)| a == b).count();
        assert!(
            ours == theirs,
            "profile {profile} on {} bytes differs at {same}",
            raw.len()
        );
    }
}

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, most: usize) -> usize {
        (self.next() % most as u64) as usize
    }
}

/// Bytes of one kind: noise, small alphabets, floats, copies, zero runs or skewed counts.
fn sample(kind: usize, len: usize, seed: u64) -> Vec<u8> {
    let mut noise = Noise(seed | 1);
    let mut out = Vec::with_capacity(len + 300);
    while out.len() < len {
        match kind {
            0 => out.push(noise.next() as u8),
            1 => out.push(b'a' + noise.below(3) as u8),
            2 => out.extend((out.len() as f32 * 0.001).sin().to_le_bytes()),
            3 if out.len() > 10 && noise.below(3) > 0 => {
                let from = out.len() - 1 - noise.below(out.len().min(40_000));
                for at in from..from + 3 + noise.below(270) {
                    out.push(out[at]);
                }
            }
            3 => out.extend((0..=noise.below(40)).map(|i| (seed >> (i % 50)) as u8)),
            4 => out.push(if noise.below(50) == 0 {
                noise.next() as u8
            } else {
                0
            }),
            _ => out.push((noise.below(9) * noise.below(9) * noise.below(4)) as u8),
        }
    }
    out.truncate(len);
    out
}

const KINDS: usize = 6;

#[test]
fn window_edges_match_zlib() {
    for (at, len) in [
        0, 1, 2, 3, 4, 259, 262, 263, 32_768, 65_274, 65_275, 65_536, 65_537,
    ]
    .into_iter()
    .enumerate()
    {
        assert_matches_zlib(&sample(at % KINDS, len, 77 + len as u64));
        assert_matches_zlib(&sample(3, len, 99 + len as u64));
    }
}

#[test]
fn matches_at_the_largest_distance_match_zlib() {
    for before in [0, 5_000, 40_000, 98_000] {
        for distance in 32_504..=32_508 {
            let mut raw = sample(0, before + distance, distance as u64);
            for len in [3, 7, 8, 40] {
                let from = raw.len() - distance;
                raw.extend_from_within(from..from + len);
                raw.extend(sample(0, 300, len as u64));
            }
            assert_matches_zlib(&raw);
        }
    }
}

#[test]
fn a_last_block_behind_the_window_matches_zlib() {
    for len in [65_000, 65_275, 65_500, 98_043, 98_300] {
        let mut raw = sample(0, len, len as u64);
        assert_matches_zlib(&raw);
        raw[..len / 2].iter_mut().for_each(|byte| *byte &= 0x3f);
        assert_matches_zlib(&raw);
    }
}

#[test]
fn inputs_that_slide_the_window_match_zlib() {
    for kind in 0..KINDS {
        assert_matches_zlib(&sample(kind, 98_042 + 13 * kind, 5 + kind as u64));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_inputs_match_zlib(kind in 0..KINDS, len in 0usize..12_000, seed in any::<u64>()) {
        assert_matches_zlib(&sample(kind, len, seed));
    }

    #[test]
    fn arbitrary_bytes_match_zlib(raw in proptest::collection::vec(any::<u8>(), 0..400)) {
        assert_matches_zlib(&raw);
    }
}
