use std::io::Read;

use super::inflate::inflate;
use crate::formats::input::{Budget, Bytes, Parse, Stop};

const GZIP: &[u8] = b"\x1f\x8b\x08";
const ZSTD: &[u8] = b"\x28\xb5\x2f\xfd";
const ZSTD_WINDOW_LOG: u32 = 27;

/// Compression wrapper identified by its magic bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrapper {
    Gzip,
    Zstd,
}

impl Wrapper {
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(GZIP) {
            Some(Self::Gzip)
        } else if bytes.starts_with(ZSTD) {
            Some(Self::Zstd)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Zstd => "zstd",
        }
    }

    pub fn expand(self, bytes: &[u8], budget: &mut Budget) -> Parse<Vec<u8>> {
        let output = match self {
            Self::Gzip => gunzip(bytes, budget)?,
            Self::Zstd => unzstd(bytes, budget)?,
        };
        budget.consume(output.len());
        Ok(output)
    }
}

/// Expand a raw deflate stream whose size and checksum are declared elsewhere.
pub fn deflate_exact(
    bytes: &[u8],
    declared: u64,
    checksum: Option<u32>,
    budget: &mut Budget,
) -> Parse<Vec<u8>> {
    let allowed = budget.allowance(bytes.len() as u64)?;
    let declared = usize::try_from(declared)
        .ok()
        .filter(|size| *size <= allowed)
        .ok_or_else(|| Stop::limit("a compressed member exceeds the expansion limit"))?;
    let (output, _) = inflate(bytes, declared)
        .map_err(|_| Stop::invalid("a compressed member is damaged or larger than declared"))?;
    budget.consume(output.len());
    if output.len() != declared || checksum.is_some_and(|sum| sum != crc32(&output)) {
        return Err(Stop::invalid(
            "a compressed member fails its integrity check",
        ));
    }
    Ok(output)
}

pub(crate) fn zstd_exact(
    bytes: &[u8],
    declared: u64,
    checksum: Option<u32>,
    budget: &mut Budget,
) -> Parse<Vec<u8>> {
    let allowed = budget.allowance(bytes.len() as u64)?;
    let declared = usize::try_from(declared)
        .ok()
        .filter(|size| *size <= allowed)
        .ok_or_else(|| Stop::limit("a compressed member exceeds the expansion limit"))?;
    let damaged = |_| Stop::invalid("a compressed member is damaged or larger than declared");
    let mut decoder = zstd::stream::read::Decoder::with_buffer(bytes).map_err(damaged)?;
    decoder.window_log_max(ZSTD_WINDOW_LOG).map_err(damaged)?;
    let mut output = Vec::new();
    decoder
        .take(declared as u64 + 1)
        .read_to_end(&mut output)
        .map_err(damaged)?;
    budget.consume(output.len());
    if output.len() != declared || checksum.is_some_and(|sum| sum != crc32(&output)) {
        return Err(Stop::invalid(
            "a compressed member fails its integrity check",
        ));
    }
    Ok(output)
}

/// Expand a zlib stream, as used by HDF5 chunks.
pub fn unzlib(bytes: &[u8], limit: usize, budget: &mut Budget) -> Parse<Vec<u8>> {
    let header = Bytes::with_order(bytes, true).u16()?;
    if header >> 8 & 15 != 8 || header % 31 != 0 || header & 0x20 != 0 {
        return Err(Stop::invalid("invalid zlib header"));
    }
    let allowed = budget.allowance(bytes.len() as u64)?.min(limit);
    let (output, used) = super::inflate::decode(bytes, allowed, true)?;
    if used != bytes.len() {
        return Err(Stop::invalid("unexpected data after the zlib stream"));
    }
    budget.consume(output.len());
    Ok(output)
}

fn gunzip(bytes: &[u8], budget: &Budget) -> Parse<Vec<u8>> {
    let limit = budget.allowance(bytes.len() as u64)?;
    let mut output = Vec::new();
    let mut input = Bytes::little(bytes);
    while input.remaining() > 0 {
        let start = output.len();
        let body = gzip_header(&mut input, bytes)?;
        let (member, used) = inflate(&bytes[body..], limit - start)?;
        output.extend_from_slice(&member);
        input = Bytes::little(bytes).at(body + used);
        let checksum = input.u32()?;
        let size = input.u32()?;
        if size != member.len() as u32 || checksum != crc32(&member) {
            return Err(Stop::invalid("the gzip stream fails its integrity check"));
        }
        budget.check_time()?;
    }
    Ok(output)
}

fn gzip_header(input: &mut Bytes, bytes: &[u8]) -> Parse<usize> {
    if input.take(3)? != GZIP {
        return Err(Stop::invalid("unexpected data after the gzip stream"));
    }
    let flags = input.u8()?;
    input.skip(6)?;
    if flags & 4 != 0 {
        let extra = input.u16()?;
        input.skip(usize::from(extra))?;
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            input.c_string()?;
        }
    }
    if flags & 2 != 0 {
        input.skip(2)?;
    }
    Ok(input.position().min(bytes.len()))
}

fn unzstd(bytes: &[u8], budget: &Budget) -> Parse<Vec<u8>> {
    let limit = budget.allowance(bytes.len() as u64)?;
    let damaged = |_| Stop::invalid("the zstd stream is damaged");
    let mut decoder = zstd::stream::read::Decoder::with_buffer(bytes).map_err(damaged)?;
    decoder.window_log_max(ZSTD_WINDOW_LOG).map_err(damaged)?;
    let mut output = Vec::new();
    decoder
        .take(limit as u64 + 1)
        .read_to_end(&mut output)
        .map_err(damaged)?;
    if output.len() > limit {
        return Err(Stop::limit(
            "the expanded data exceeds the inspection limit",
        ));
    }
    Ok(output)
}

pub fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = if value & 1 == 1 {
                    value >> 1 ^ 0xedb8_8320
                } else {
                    value >> 1
                };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    let update = |sum: u32, byte: &u8| sum >> 8 ^ TABLE[((sum ^ u32::from(*byte)) & 255) as usize];
    !bytes.iter().fold(u32::MAX, update)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::input::Limits;

    fn gzip(payload: &[u8]) -> Vec<u8> {
        let size = payload.len() as u16;
        let mut bytes = b"\x1f\x8b\x08\x08\0\0\0\0\0\xffname\0\x01".to_vec();
        bytes.extend(size.to_le_bytes());
        bytes.extend((!size).to_le_bytes());
        bytes.extend(payload);
        bytes.extend(crc32(payload).to_le_bytes());
        bytes.extend(u32::from(size).to_le_bytes());
        bytes
    }

    #[test]
    fn gzip_members_are_checked_and_joined() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        let limits = Limits::default();
        let mut stream = gzip(b"first ");
        stream.extend(gzip(b"second"));
        let mut budget = Budget::new(&limits);
        let output = Wrapper::Gzip.expand(&stream, &mut budget).unwrap();
        assert_eq!(output, b"first second");
        let last = stream.len() - 5;
        stream[last] ^= 1;
        assert!(Wrapper::Gzip.expand(&stream, &mut budget).is_err());
        stream.truncate(last);
        assert!(Wrapper::Gzip.expand(&stream, &mut budget).is_err());
    }

    #[test]
    fn expansion_is_cumulative_and_limited_by_ratio() {
        let limits = Limits {
            expanded_bytes: 150_000,
            ..Limits::default()
        };
        let mut budget = Budget::new(&limits);
        let small = zstd::encode_all(&[7u8; 60_000][..], 3).unwrap();
        for _ in 0..2 {
            assert!(Wrapper::Zstd.expand(&small, &mut budget).is_ok());
        }
        let third = Wrapper::Zstd.expand(&small, &mut budget);
        assert!(matches!(third, Err(Stop::Limit(_))));

        let limits = Limits::default();
        let bomb = zstd::encode_all(&vec![0u8; 8 << 20][..], 3).unwrap();
        let expanded = Wrapper::Zstd.expand(&bomb, &mut Budget::new(&limits));
        assert!(matches!(expanded, Err(Stop::Limit(_))));
    }

    #[test]
    fn zstd_exact_checks_declared_length_and_crc() {
        let payload = b"fusion zstd payload";
        let packed = zstd::encode_all(&payload[..], 3).unwrap();
        let sum = crc32(payload);
        let limits = Limits::default();
        let mut budget = Budget::new(&limits);
        let out = zstd_exact(&packed, payload.len() as u64, Some(sum), &mut budget).unwrap();
        assert_eq!(out, payload);
        assert!(zstd_exact(&packed, payload.len() as u64, Some(sum ^ 1), &mut budget).is_err());
        assert!(zstd_exact(&packed, payload.len() as u64 - 1, Some(sum), &mut budget).is_err());
        assert!(zstd_exact(&packed, payload.len() as u64 + 1, Some(sum), &mut budget).is_err());
    }
}
