//! Reversible rearrangement of fixed-width binary records.

/// Record widths that cover scalar, vector and column data in 4- and 8-byte numbers.
const WIDTHS: [u8; 5] = [4, 8, 12, 16, 24];

/// How one stored chunk was rearranged; its serialized form is a nonzero byte.
///
/// Whole records are split into one plane per byte position. With `delta`, each plane then holds
/// differences between neighboring bytes. An incomplete last record stays at the end unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Planes {
    width: u8,
    delta: bool,
}

impl Planes {
    pub fn all() -> impl Iterator<Item = Self> {
        WIDTHS
            .into_iter()
            .flat_map(|width| [false, true].map(|delta| Self { width, delta }))
    }

    pub fn delta(self) -> bool {
        self.delta
    }

    pub fn with_delta(self) -> Self {
        Self {
            delta: true,
            ..self
        }
    }

    pub fn to_byte(self) -> u8 {
        self.width | u8::from(self.delta)
    }

    pub fn from_byte(byte: u8) -> Option<Self> {
        let width = byte & !1;
        WIDTHS.contains(&width).then_some(Self {
            width,
            delta: byte & 1 == 1,
        })
    }

    fn split(self, len: usize) -> (usize, usize) {
        let count = len / usize::from(self.width);
        (count, count * usize::from(self.width))
    }

    pub fn apply(self, raw: &[u8]) -> Vec<u8> {
        let width = usize::from(self.width);
        let (count, whole) = self.split(raw.len());
        let mut out = raw.to_vec();
        if count == 0 {
            return out;
        }
        for (lane, plane) in out[..whole].chunks_exact_mut(count).enumerate() {
            let column = raw[lane..whole].iter().step_by(width);
            if self.delta {
                let mut last = 0;
                for (to, &byte) in plane.iter_mut().zip(column) {
                    *to = byte.wrapping_sub(last);
                    last = byte;
                }
            } else {
                for (to, &byte) in plane.iter_mut().zip(column) {
                    *to = byte;
                }
            }
        }
        out
    }

    pub fn undo(self, stored: &[u8]) -> Vec<u8> {
        let width = usize::from(self.width);
        let (count, whole) = self.split(stored.len());
        let mut out = stored.to_vec();
        if count == 0 {
            return out;
        }
        for (lane, plane) in stored[..whole].chunks_exact(count).enumerate() {
            let column = out[lane..whole].iter_mut().step_by(width);
            if self.delta {
                let mut last = 0u8;
                for (to, &byte) in column.zip(plane) {
                    last = last.wrapping_add(byte);
                    *to = last;
                }
            } else {
                for (to, &byte) in column.zip(plane) {
                    *to = byte;
                }
            }
        }
        out
    }
}
