//! Exact reproduction of raw DEFLATE streams written by stock zlib.
//!
//! The bundled zlib is part of the storage format. Its output decides whether a stored stream
//! can be rebuilt, so the dependency is pinned and golden tests cover every profile.

use std::ffi::c_int;
use std::mem::{size_of, MaybeUninit};

use libz_sys as z;

const RAW_WINDOW_BITS: c_int = -15;
const COMPARE_BYTES: usize = 32 * 1024;

/// Encoder settings that zlib's own callers vary: the level and the memory level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Profile(u8);

impl Profile {
    /// Likely settings first: the default, the fastest, then the rest.
    const LEVELS: [u8; 9] = [6, 1, 9, 7, 5, 4, 3, 2, 8];
    const TIGHT_MEMORY: u8 = 16;

    pub fn from_byte(byte: u8) -> Option<Self> {
        (1..=9)
            .contains(&(byte & !Self::TIGHT_MEMORY))
            .then_some(Self(byte))
    }

    pub fn to_byte(self) -> u8 {
        self.0
    }

    fn level(self) -> c_int {
        c_int::from(self.0 & !Self::TIGHT_MEMORY)
    }

    fn memory(self) -> c_int {
        if self.0 & Self::TIGHT_MEMORY == 0 {
            8
        } else {
            9
        }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        [0, Self::TIGHT_MEMORY]
            .into_iter()
            .flat_map(|memory| Self::LEVELS.map(|level| Self(level | memory)))
    }
}

struct Encoder(Box<z::z_stream>);

impl Encoder {
    fn new(profile: Profile) -> Option<Self> {
        let mut stream = Box::new(MaybeUninit::<z::z_stream>::zeroed());
        let status = unsafe {
            z::deflateInit2_(
                stream.as_mut_ptr(),
                profile.level(),
                z::Z_DEFLATED,
                RAW_WINDOW_BITS,
                profile.memory(),
                z::Z_DEFAULT_STRATEGY,
                z::zlibVersion(),
                size_of::<z::z_stream>() as c_int,
            )
        };
        (status == z::Z_OK).then(|| Self(unsafe { stream.assume_init() }))
    }

    /// Compress `input`, passing each filled part of `buffer` to `accept` until it refuses.
    fn run(
        mut self,
        mut input: &[u8],
        buffer: &mut [u8],
        mut accept: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        let room = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        loop {
            let take = u32::try_from(input.len()).unwrap_or(u32::MAX);
            let last = take as usize == input.len();
            self.0.next_in = input.as_ptr().cast_mut();
            self.0.avail_in = take;
            loop {
                self.0.next_out = buffer.as_mut_ptr();
                self.0.avail_out = room;
                let flush = if last { z::Z_FINISH } else { z::Z_NO_FLUSH };
                let status = unsafe { z::deflate(&mut *self.0, flush) };
                let filled = (room - self.0.avail_out) as usize;
                if !accept(&buffer[..filled]) {
                    return false;
                }
                match status {
                    z::Z_STREAM_END => return true,
                    z::Z_OK | z::Z_BUF_ERROR if self.0.avail_out == 0 => {}
                    z::Z_OK if !last && self.0.avail_in == 0 => break,
                    _ => return false,
                }
            }
            input = &input[take as usize..];
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { z::deflateEnd(&mut *self.0) };
    }
}

/// Rebuild a stream of exactly `packed_len` bytes, or `None` if these inputs cannot produce it.
pub(crate) fn compress(raw: &[u8], profile: Profile, packed_len: usize) -> Option<Vec<u8>> {
    let mut packed = Vec::with_capacity(packed_len);
    let mut buffer = vec![0; packed_len.clamp(64, COMPARE_BYTES)];
    let finished = Encoder::new(profile)?.run(raw, &mut buffer, |part| {
        let fits = part.len() <= packed_len - packed.len();
        if fits {
            packed.extend_from_slice(part);
        }
        fits
    });
    (finished && packed.len() == packed_len).then_some(packed)
}

/// Whether zlib could have written `packed` bytes for `raw` bytes; it hardly expands any input.
pub(super) fn plausible(raw: u64, packed: u64) -> bool {
    packed <= raw.saturating_add(raw / 8).saturating_add(64)
}

fn reproduces(raw: &[u8], packed: &[u8], profile: Profile, buffer: &mut [u8]) -> bool {
    let mut rest = packed;
    let Some(encoder) = Encoder::new(profile) else {
        return false;
    };
    encoder.run(raw, buffer, |part| match rest.strip_prefix(part) {
        Some(tail) => {
            rest = tail;
            true
        }
        None => false,
    }) && rest.is_empty()
}

/// Find the settings that turn `raw` back into `packed`. `hint` is tried first.
pub(crate) fn identify(raw: &[u8], packed: &[u8], hint: Option<Profile>) -> Option<Profile> {
    if !plausible(raw.len() as u64, packed.len() as u64) {
        return None;
    }
    let mut buffer = vec![0; packed.len().clamp(64, COMPARE_BYTES)];
    let others = Profile::all().filter(|profile| Some(*profile) != hint);
    hint.into_iter()
        .chain(others)
        .find(|&profile| reproduces(raw, packed, profile, &mut buffer))
}

/// Compress without knowing the output length, for fixtures.
#[cfg(test)]
pub(super) fn stream(raw: &[u8], profile: Profile, mut accept: impl FnMut(&[u8])) -> bool {
    let mut buffer = vec![0; COMPARE_BYTES];
    Encoder::new(profile).is_some_and(|encoder| {
        encoder.run(raw, &mut buffer, |part| {
            accept(part);
            true
        })
    })
}
