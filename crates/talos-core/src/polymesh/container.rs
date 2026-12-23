use std::io::{self, Read, Write};
use std::path::Path;

use super::foam::{bad, mmap, Mesh, Result};

pub const MAGIC: &[u8; 8] = b"TPMDLT\x01\0";
pub const BASE_FILES: [&str; 5] = ["points", "boundary", "faces", "owner", "neighbour"];
pub const OUTPUT_FILES: [&str; 3] = ["faces", "owner", "neighbour"];
pub const MAP_BLOCK: usize = 262_144;
pub const FACE_BLOCK: usize = 65_536;
pub const WORD_LIMIT: usize = 1 << 20;
const FRAMING_LIMIT: usize = 4 << 20;

pub struct Writer<W> {
    inner: W,
    hash: blake3::Hasher,
    pub bytes: u64,
}

impl<W: Write> Writer<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            hash: blake3::Hasher::new(),
            bytes: 0,
        }
    }

    pub fn raw(&mut self, bytes: &[u8]) -> Result<()> {
        self.inner.write_all(bytes)?;
        self.hash.update(bytes);
        self.bytes += bytes.len() as u64;
        Ok(())
    }

    pub fn u32(&mut self, word: u32) -> Result<()> {
        self.raw(&word.to_le_bytes())
    }

    pub fn blob(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() > FRAMING_LIMIT {
            return Err(bad("OpenFOAM framing region exceeds 4 MiB"));
        }
        self.u32(bytes.len() as u32)?;
        self.raw(bytes)
    }

    pub fn finish(mut self) -> Result<u64> {
        self.inner.write_all(self.hash.finalize().as_bytes())?;
        self.inner.flush()?;
        Ok(self.bytes + 32)
    }
}

pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn verified(bytes: &'a [u8]) -> Result<Self> {
        let len = bytes
            .len()
            .checked_sub(32)
            .ok_or_else(|| bad("truncated patch"))?;
        let (body, digest) = bytes.split_at(len);
        if !body.starts_with(MAGIC) {
            return Err(bad("invalid or unsupported topology patch magic/version"));
        }
        if blake3::hash(body).as_bytes() != digest {
            return Err(bad("topology patch BLAKE3 mismatch"));
        }
        Ok(Self {
            rest: &body[MAGIC.len()..],
        })
    }

    pub fn raw(&mut self, len: usize) -> Result<&'a [u8]> {
        let (data, rest) = self
            .rest
            .split_at_checked(len)
            .ok_or_else(|| bad("truncated topology patch field"))?;
        self.rest = rest;
        Ok(data)
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.raw(4)?.try_into().unwrap()))
    }

    pub fn blob(&mut self) -> Result<&'a [u8]> {
        let len = self.u32()? as usize;
        if len > FRAMING_LIMIT {
            return Err(bad("topology patch framing region exceeds 4 MiB"));
        }
        self.raw(len)
    }

    pub fn finish(&self) -> Result<()> {
        if !self.rest.is_empty() {
            return Err(bad("unexpected data after the final topology block"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct Identity {
    len: u64,
    hash: [u8; 32],
}

impl Identity {
    const WIRE_SIZE: usize = 8 + 32;

    pub(super) fn measured(len: u64, hash: blake3::Hash) -> Self {
        Self {
            len,
            hash: *hash.as_bytes(),
        }
    }

    pub fn of(path: &Path) -> Result<Self> {
        let bytes = mmap(path).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", path.display()))
        })?;
        Ok(Self {
            len: bytes.len() as u64,
            hash: *blake3::hash(&bytes).as_bytes(),
        })
    }

    pub fn write(&self, out: &mut Writer<impl Write>) -> Result<()> {
        out.raw(&self.len.to_le_bytes())?;
        out.raw(&self.hash)
    }

    pub fn read(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            len: u64::from_le_bytes(input.raw(8)?.try_into().unwrap()),
            hash: input.raw(32)?.try_into().unwrap(),
        })
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        let actual = Self::of(path)?;
        self.verify_measured(actual, path)
    }

    pub(super) fn verify_measured(&self, actual: Self, path: &Path) -> Result<()> {
        if actual.len != self.len || actual.hash != self.hash {
            return Err(bad(format!(
                "{}: topology identity (length/BLAKE3) mismatch",
                path.display()
            )));
        }
        Ok(())
    }
}

pub(crate) fn scratch_output_lengths(
    mut patch: impl Read,
) -> Result<Option<[(&'static str, u64); OUTPUT_FILES.len()]>> {
    let mut header =
        [0; MAGIC.len() + (BASE_FILES.len() + OUTPUT_FILES.len()) * Identity::WIRE_SIZE];
    match patch.read_exact(&mut header) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        result => result?,
    }
    let Some(rest) = header.strip_prefix(MAGIC.as_slice()) else {
        return Ok(None);
    };
    let mut input = Reader { rest };
    for _ in BASE_FILES {
        Identity::read(&mut input)?;
    }
    let mut outputs = OUTPUT_FILES.map(|name| (name, 0));
    for (_, length) in &mut outputs {
        *length = Identity::read(&mut input)?.len;
    }
    Ok(Some(outputs))
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub points: usize,
    pub faces: usize,
    pub cells: usize,
    pub internal: usize,
    pub neighbours: usize,
    pub labels: usize,
}

impl Layout {
    pub fn of(mesh: &Mesh) -> Self {
        Self {
            points: mesh.n_points,
            faces: mesh.faces.len(),
            cells: mesh.incidence.degree.len(),
            internal: mesh.incidence.internal,
            neighbours: mesh.incidence.neighbour_count(),
            labels: mesh.faces.label_count(),
        }
    }

    fn validate(&self) -> Result<()> {
        if [
            self.points,
            self.faces,
            self.cells,
            self.internal,
            self.neighbours,
            self.labels,
        ]
        .into_iter()
        .any(|n| n > i32::MAX as usize)
            || self.internal > self.faces
            || (self.neighbours != self.internal && self.neighbours != self.faces)
            || self.labels < self.faces.saturating_mul(3)
            || self.cells > self.faces + self.internal
        {
            return Err(bad("invalid topology patch mesh counts"));
        }
        Ok(())
    }

    pub fn write(&self, out: &mut Writer<impl Write>) -> Result<()> {
        self.validate()?;
        for count in [
            self.points,
            self.faces,
            self.cells,
            self.internal,
            self.neighbours,
            self.labels,
        ] {
            out.u32(count as u32)?;
        }
        Ok(())
    }

    pub fn read(input: &mut Reader<'_>) -> Result<Self> {
        let layout = Self {
            points: input.u32()? as usize,
            faces: input.u32()? as usize,
            cells: input.u32()? as usize,
            internal: input.u32()? as usize,
            neighbours: input.u32()? as usize,
            labels: input.u32()? as usize,
        };
        layout.validate()?;
        Ok(layout)
    }

    pub fn verify_file_lengths(&self, framing: &[&[u8]; 7], target: &[Identity; 3]) -> Result<()> {
        let lengths = [
            framing[0].len()
                + (self.faces + 1) * 4
                + framing[1].len()
                + self.labels * 4
                + framing[2].len(),
            framing[3].len() + self.faces * 4 + framing[4].len(),
            framing[5].len() + self.neighbours * 4 + framing[6].len(),
        ];
        if lengths
            .into_iter()
            .zip(target)
            .any(|(len, identity)| len as u64 != identity.len)
        {
            return Err(bad(
                "topology patch counts disagree with reconstructed file lengths",
            ));
        }
        Ok(())
    }
}

pub struct Pack {
    zstd: zstd::bulk::Compressor<'static>,
    shuffled: Vec<u8>,
    compressed: Vec<u8>,
}

impl Pack {
    pub fn new() -> Result<Self> {
        Ok(Self {
            zstd: zstd::bulk::Compressor::new(3)?,
            shuffled: Vec::new(),
            compressed: Vec::new(),
        })
    }

    pub fn words(
        &mut self,
        out: &mut Writer<impl Write>,
        words: &[u32],
        differences: bool,
    ) -> Result<u64> {
        let start = out.bytes;
        let len = words.len();
        if len == 0 {
            return Ok(0);
        }
        if len > WORD_LIMIT {
            return Err(bad("topology frame exceeds maximum word count"));
        }
        self.shuffled.resize(len * 4, 0);
        let mut previous = 0_u32;
        for (i, &word) in words.iter().enumerate() {
            let encoded = if differences {
                word.wrapping_sub(previous)
            } else {
                word
            };
            previous = word;
            for (lane, byte) in encoded.to_le_bytes().into_iter().enumerate() {
                self.shuffled[lane * len + i] = byte;
            }
        }
        self.compressed.clear();
        self.compressed
            .reserve(zstd::zstd_safe::compress_bound(self.shuffled.len()));
        let size = self
            .zstd
            .compress_to_buffer(&self.shuffled, &mut self.compressed)?;
        out.u32(size as u32)?;
        out.raw(&self.compressed)?;
        Ok(out.bytes - start)
    }

    pub fn map(
        &mut self,
        out: &mut Writer<impl Write>,
        mut words: impl Iterator<Item = u32>,
    ) -> Result<u64> {
        let mut block = Vec::with_capacity(MAP_BLOCK);
        let start = out.bytes;
        loop {
            block.clear();
            block.extend(words.by_ref().take(MAP_BLOCK));
            if block.is_empty() {
                return Ok(out.bytes - start);
            }
            self.words(out, &block, true)?;
        }
    }
}

pub struct Unpack {
    zstd: zstd::bulk::Decompressor<'static>,
    shuffled: Vec<u8>,
}

impl Unpack {
    pub fn new() -> Result<Self> {
        Ok(Self {
            zstd: zstd::bulk::Decompressor::new()?,
            shuffled: Vec::new(),
        })
    }

    pub fn words(
        &mut self,
        input: &mut Reader<'_>,
        dst: &mut Vec<u32>,
        len: usize,
        differences: bool,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        if len > WORD_LIMIT {
            return Err(bad("invalid topology frame word count"));
        }
        let size = input.u32()? as usize;
        if size == 0 || size > zstd::zstd_safe::compress_bound(len * 4) {
            return Err(bad("invalid topology frame compressed size"));
        }
        let wire = input.raw(size)?;
        self.shuffled.resize(len * 4, 0);
        if self
            .zstd
            .decompress_to_buffer(wire, self.shuffled.as_mut_slice())?
            != len * 4
        {
            return Err(bad("topology frame decompressed to the wrong size"));
        }
        let mut previous = 0_u32;
        for i in 0..len {
            let encoded = u32::from_le_bytes([
                self.shuffled[i],
                self.shuffled[len + i],
                self.shuffled[2 * len + i],
                self.shuffled[3 * len + i],
            ]);
            let word = if differences {
                encoded.wrapping_add(previous)
            } else {
                encoded
            };
            previous = word;
            dst.push(word);
        }
        Ok(())
    }

    pub fn map(&mut self, input: &mut Reader<'_>, len: usize) -> Result<Vec<u32>> {
        if len.div_ceil(MAP_BLOCK) > input.rest.len() / 5 {
            return Err(bad("truncated topology map"));
        }
        let mut result = Vec::new();
        result
            .try_reserve_exact(len)
            .map_err(|error| bad(format!("cannot allocate declared topology map: {error}")))?;
        for start in (0..len).step_by(MAP_BLOCK) {
            self.words(input, &mut result, (len - start).min(MAP_BLOCK), true)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET_SIZES: [u64; OUTPUT_FILES.len()] = [12, (1 << 32) + 7, 0];

    fn identity_prefix() -> Vec<u8> {
        let mut header = Vec::new();
        let mut output = Writer::new(&mut header);
        output.raw(MAGIC).unwrap();
        let hash = blake3::hash(b"identity");
        for length in [9; BASE_FILES.len()].into_iter().chain(TARGET_SIZES) {
            Identity::measured(length, hash).write(&mut output).unwrap();
        }
        header
    }

    #[test]
    fn scratch_estimator_reads_only_the_unverified_identity_prefix() {
        let mut bytes = identity_prefix();
        let prefix_len = bytes.len();
        bytes.extend_from_slice(&[0; 32]);
        let mut input = io::Cursor::new(bytes.as_slice());
        let expected = [("faces", 12), ("owner", (1 << 32) + 7), ("neighbour", 0)];
        assert_eq!(scratch_output_lengths(&mut input).unwrap(), Some(expected));
        assert_eq!(input.position(), prefix_len as u64);
        assert!(Reader::verified(&bytes).is_err());
    }

    #[test]
    fn scratch_estimator_ignores_short_or_unrecognized_headers() {
        let mut bytes = identity_prefix();
        for length in 0..bytes.len() {
            assert_eq!(scratch_output_lengths(&bytes[..length]).unwrap(), None);
        }
        bytes[0] ^= 1;
        assert_eq!(scratch_output_lengths(bytes.as_slice()).unwrap(), None);
    }
}
