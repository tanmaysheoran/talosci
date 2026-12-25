//! Exact reproduction of raw DEFLATE streams written by stock zlib.

use super::zlib;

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

    fn level(self) -> u8 {
        self.0 & !Self::TIGHT_MEMORY
    }

    fn memory(self) -> u8 {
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

/// Rebuild a stream of exactly `packed_len` bytes, or `None` if these inputs cannot produce it.
pub(crate) fn compress(raw: &[u8], profile: Profile, packed_len: usize) -> Option<Vec<u8>> {
    let mut packed = Vec::with_capacity(packed_len);
    let finished = zlib::encode(raw, profile.level(), profile.memory(), |part| {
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

fn reproduces(raw: &[u8], packed: &[u8], profile: Profile) -> bool {
    let mut rest = packed;
    zlib::encode(raw, profile.level(), profile.memory(), |part| {
        rest.strip_prefix(part).map(|tail| rest = tail).is_some()
    }) && rest.is_empty()
}

/// Find the settings that turn `raw` back into `packed`. `hint` is tried first.
pub(crate) fn identify(raw: &[u8], packed: &[u8], hint: Option<Profile>) -> Option<Profile> {
    if !plausible(raw.len() as u64, packed.len() as u64) {
        return None;
    }
    let others = Profile::all().filter(|profile| Some(*profile) != hint);
    hint.into_iter()
        .chain(others)
        .find(|&profile| reproduces(raw, packed, profile))
}

/// Compress without knowing the output length, for fixtures.
#[cfg(test)]
pub(crate) fn stream(raw: &[u8], profile: Profile, mut accept: impl FnMut(&[u8])) -> bool {
    zlib::encode(raw, profile.level(), profile.memory(), |part| {
        accept(part);
        true
    })
}
