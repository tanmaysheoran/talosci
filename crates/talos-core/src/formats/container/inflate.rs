use crate::formats::input::{Parse, Stop};
use flate2::{Decompress, FlushDecompress, Status};

pub fn inflate(data: &[u8], limit: usize) -> Parse<(Vec<u8>, usize)> {
    decode(data, limit, false)
}

/// Expand a raw DEFLATE stream at the start of `data`, returning its output and length.
pub(crate) fn inflate_raw(data: &[u8], limit: usize) -> Option<(Vec<u8>, usize)> {
    decode(data, limit, false).ok()
}

/// Like [`inflate_raw`] for a zlib stream, including its header and verified checksum.
pub(crate) fn inflate_zlib(data: &[u8], limit: usize) -> Option<(Vec<u8>, usize)> {
    decode(data, limit, true).ok()
}

pub(super) fn decode(data: &[u8], limit: usize, zlib: bool) -> Parse<(Vec<u8>, usize)> {
    let mut decoder = Decompress::new(zlib);
    let mut output = Vec::new();
    let mut buffer = [0; 32_768];
    loop {
        let pos = decoder.total_in() as usize;
        let capacity = buffer.len().min((limit - output.len()).saturating_add(1));
        let status = decoder
            .decompress(&data[pos..], &mut buffer[..capacity], FlushDecompress::None)
            .map_err(|_| Stop::invalid("invalid DEFLATE stream"))?;
        let used = decoder.total_in() as usize;
        let count = decoder.total_out() as usize - output.len();
        if count > limit - output.len() {
            return Err(Stop::limit("compressed data exceeds the expansion limit"));
        }
        if status != Status::StreamEnd && pos == used && count == 0 {
            return Err(Stop::invalid("truncated DEFLATE stream"));
        }
        output.extend_from_slice(&buffer[..count]);
        if status == Status::StreamEnd {
            return Ok((output, used));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(fields: &[&str]) -> Vec<u8> {
        let bits: Vec<char> = fields.concat().chars().collect();
        let byte = |bits: &[char]| {
            let set = bits.iter().enumerate().filter(|(_, bit)| **bit == '1');
            set.fold(0u8, |byte, (at, _)| byte | 1 << at)
        };
        bits.chunks(8).map(byte).collect()
    }

    fn dynamic() -> Vec<u8> {
        let mut fields = vec!["1", "01", "10000", "11000", "0111"];
        let code_lengths = [0, 0, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 3, 0, 2];
        fields.extend(code_lengths.map(|n| ["000", "100", "010", "110"][n]));
        fields.extend([
            "10", "0110101", "00", "111", "10", "1111111", "10", "0001000",
        ]);
        fields.extend(["01", "01", "00", "110", "110", "00"]);
        fields.extend(["0", "10", "10", "111", "0", "111", "1", "0", "110"]);
        pack(&fields)
    }

    #[test]
    fn expands_stored_fixed_and_dynamic_blocks() {
        let stored = b"\x01\x03\x00\xfc\xffabctail";
        assert_eq!(inflate(stored, 3).unwrap(), (b"abc".to_vec(), 8));
        let fixed = b"\x4b\x4c\x84\x01\x00";
        assert_eq!(inflate(fixed, 100).unwrap(), (b"aaaaaaaaaa".to_vec(), 5));
        let dynamic = dynamic();
        let expected = (b"abbbbbbbba".to_vec(), dynamic.len());
        assert_eq!(inflate(&dynamic, 10).unwrap(), expected);
    }

    #[test]
    fn stops_at_the_limit_and_rejects_damage() {
        let dynamic = dynamic();
        assert!(matches!(inflate(&dynamic, 9), Err(Stop::Limit(_))));
        assert!(matches!(inflate(b"\x07", 9), Err(Stop::Invalid(_))));
        for end in 0..dynamic.len() {
            assert!(inflate(&dynamic[..end], 100).is_err());
        }
        for at in 0..dynamic.len() * 8 {
            let mut damaged = dynamic.clone();
            damaged[at / 8] ^= 1 << (at % 8);
            let _ = inflate(&damaged, 100);
        }
    }

    #[test]
    fn checks_zlib_checksum_and_input_length() {
        use flate2::{write::ZlibEncoder, Compression};
        use std::io::Write;
        let source = vec![b'a'; 96 * 1024];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&source).unwrap();
        let mut stream = encoder.finish().unwrap();
        let (output, used) = decode(&stream, source.len(), true).unwrap();
        assert_eq!(output, source);
        assert_eq!(used, stream.len());
        assert!(decode(&stream, source.len() - 1, true).is_err());
        *stream.last_mut().unwrap() ^= 1;
        assert!(decode(&stream, source.len(), true).is_err());
    }
}
