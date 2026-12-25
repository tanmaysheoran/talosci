use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::formats::container::compression::{crc32, unzlib};
use crate::formats::input::{Budget, Bytes, Limits};

use super::super::Result;
use super::streams::MAX_PREVIEW_BYTES;

const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_DIM: u32 = 2048;

pub(super) fn decode(data: &[u8]) -> Result<Vec<u8>> {
    if validate_png(data) {
        return Ok(data.to_vec());
    }
    let bitmap = Bitmap::read(data)
        .or_else(|| {
            let mut input = Bytes::little(data);
            let length = input.size(4).ok()?;
            if length != input.remaining() {
                return None;
            }
            Bitmap::read(input.take(length).ok()?)
        })
        .ok_or("invalid or unsupported SOLIDWORKS BMP/DIB preview")?;
    encode_png(bitmap)
}

fn validate_png(data: &[u8]) -> bool {
    if data.len() > MAX_PREVIEW_BYTES || data.len() < 33 || !data.starts_with(PNG_SIG) {
        return false;
    }
    let mut pos = PNG_SIG.len();
    let mut row_size = 0;
    let mut pixel_bytes = 0;
    let mut compressed = Vec::new();
    let mut after_data = false;
    for chunk in 0..256 {
        let Some(fields) = data.get(pos..pos + 8) else {
            return false;
        };
        let len = u32::from_be_bytes(fields[..4].try_into().unwrap()) as usize;
        let kind = &fields[4..];
        let Some(end) = (pos + 8).checked_add(len) else {
            return false;
        };
        let Some(next) = end.checked_add(4).filter(|&next| next <= data.len()) else {
            return false;
        };
        if !kind.iter().all(u8::is_ascii_alphabetic)
            || crc32(&data[pos + 4..end]) != u32::from_be_bytes(data[end..next].try_into().unwrap())
        {
            return false;
        }
        let payload = &data[pos + 8..end];
        match kind {
            b"IHDR" if chunk == 0 && len == 13 => {
                let width = u32::from_be_bytes(payload[..4].try_into().unwrap());
                let height = u32::from_be_bytes(payload[4..8].try_into().unwrap());
                let channels = match &payload[8..] {
                    [8, 2, 0, 0, 0] => 3,
                    [8, 6, 0, 0, 0] => 4,
                    _ => return false,
                };
                if !(1..=MAX_DIM).contains(&width) || !(1..=MAX_DIM).contains(&height) {
                    return false;
                }
                row_size = 1 + width as usize * channels;
                pixel_bytes = row_size * height as usize;
            }
            _ if row_size == 0 => return false,
            b"IDAT" if !after_data => compressed.extend_from_slice(payload),
            b"IEND" if len == 0 && next == data.len() && !compressed.is_empty() => {
                let limits = Limits {
                    member_bytes: pixel_bytes as u64,
                    expanded_bytes: pixel_bytes as u64,
                    expansion_ratio: pixel_bytes as u64,
                    ..Limits::default()
                };
                return unzlib(&compressed, pixel_bytes, &mut Budget::new(&limits)).is_ok_and(
                    |pixels| {
                        pixels.len() == pixel_bytes
                            && pixels.chunks_exact(row_size).all(|row| row[0] <= 4)
                    },
                );
            }
            _ if kind[0].is_ascii_lowercase() && kind != b"tRNS" => {
                after_data = !compressed.is_empty();
            }
            _ => return false,
        }
        pos = next;
    }
    false
}

fn put_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let sum = crc32(&out[start..]);
    out.extend_from_slice(&sum.to_be_bytes());
}

struct Bitmap<'a> {
    width: usize,
    height: usize,
    top_down: bool,
    pixels: &'a [u8],
    palette: &'a [u8],
    bits: u16,
    rle: bool,
}

impl<'a> Bitmap<'a> {
    fn read(raw: &'a [u8]) -> Option<Self> {
        let mut input = Bytes::little(raw);
        let pixel_offset = if raw.starts_with(b"BM") {
            input.skip(10).ok()?;
            Some(input.size(4).ok()?)
        } else {
            None
        };
        if input.u32().ok()? != 40 {
            return None;
        }
        let width = input.u32().ok()?;
        let height = input.u32().ok()? as i32;
        if !(1..=MAX_DIM).contains(&width)
            || !(1..=MAX_DIM).contains(&height.unsigned_abs())
            || input.u16().ok()? != 1
        {
            return None;
        }
        let (bits, compression) = (input.u16().ok()?, input.u32().ok()?);
        let rle = match (bits, compression) {
            (8, 1) if height > 0 => true,
            (24 | 32, 0) => false,
            _ => return None,
        };
        let size = input.size(4).ok()?;
        input.skip(8).ok()?;
        let used_colors = input.size(4).ok()?;
        input.skip(4).ok()?;
        let palette = if rle {
            let count = if used_colors == 0 { 256 } else { used_colors };
            if count > 256 {
                return None;
            }
            input.take(4 * count).ok()?
        } else {
            &[]
        };
        let width = width as usize;
        let top_down = height < 0;
        let height = height.unsigned_abs() as usize;
        let start = pixel_offset.unwrap_or(input.position());
        if start < input.position() {
            return None;
        }
        let needed = if rle {
            size
        } else {
            (width * usize::from(bits / 8)).next_multiple_of(4) * height
        };
        let pixels = raw.get(start..start.checked_add(needed)?)?;
        Some(Self {
            width,
            height,
            top_down,
            pixels,
            palette,
            bits,
            rle,
        })
    }

    fn scanlines(&self) -> Option<Vec<u8>> {
        let stride = 1 + self.width * 3;
        let mut scanlines = Vec::with_capacity(self.height * stride);
        if self.rle {
            let indices = decode_rle(self.pixels, self.width, self.height)?;
            for row in indices.rchunks_exact(self.width) {
                scanlines.push(0);
                for &index in row {
                    let pos = usize::from(index) * 4;
                    let bgr = self.palette.get(pos..pos + 3)?;
                    scanlines.extend_from_slice(&[bgr[2], bgr[1], bgr[0]]);
                }
            }
        } else {
            let step = usize::from(self.bits / 8);
            let bmp_stride = (self.width * step).next_multiple_of(4);
            for y in 0..self.height {
                let sy = if self.top_down {
                    y
                } else {
                    self.height - 1 - y
                };
                let row = &self.pixels[sy * bmp_stride..sy * bmp_stride + self.width * step];
                scanlines.push(0);
                for pixel in row.chunks_exact(step) {
                    scanlines.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                }
            }
        }
        Some(scanlines)
    }
}

fn decode_rle(raw: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    let mut input = Bytes::little(raw);
    let mut indices = vec![0; width * height];
    let (mut x, mut y) = (0, 0);
    while input.remaining() >= 2 {
        let count = usize::from(input.u8().ok()?);
        let value = input.u8().ok()?;
        match (count, value) {
            (0, 0) if y < height => {
                x = 0;
                y += 1;
            }
            (0, 1) => return (input.remaining() == 0).then_some(indices),
            (0, 2) => {
                x += usize::from(input.u8().ok()?);
                y += usize::from(input.u8().ok()?);
                if x >= width || y >= height {
                    return None;
                }
            }
            _ => {
                let len = if count == 0 {
                    usize::from(value)
                } else {
                    count
                };
                if y >= height || x + len > width {
                    return None;
                }
                let start = y * width + x;
                let output = &mut indices[start..start + len];
                if count == 0 {
                    output.copy_from_slice(input.take(len).ok()?);
                    input.skip(len % 2).ok()?;
                } else {
                    output.fill(value);
                }
                x += len;
            }
        }
    }
    None
}

fn encode_png(bitmap: Bitmap<'_>) -> Result<Vec<u8>> {
    let scanlines = bitmap.scanlines().ok_or("invalid RLE8 preview pixels")?;
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&scanlines).map_err(|e| e.to_string())?;
    let idat = enc.finish().map_err(|e| e.to_string())?;
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(bitmap.width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(bitmap.height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = PNG_SIG.to_vec();
    put_chunk(&mut png, b"IHDR", &ihdr);
    put_chunk(&mut png, b"IDAT", &idat);
    put_chunk(&mut png, b"IEND", &[]);
    if png.len() > MAX_PREVIEW_BYTES {
        return Err("encoded preview PNG exceeds 8 MiB limit".into());
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_checks_dimensions_and_decompressed_rows() {
        let png = |width: u32, height: u32, pixels: &[u8]| {
            let mut ihdr = width.to_be_bytes().to_vec();
            ihdr.extend_from_slice(&height.to_be_bytes());
            ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
            let mut zlib = ZlibEncoder::new(Vec::new(), Compression::fast());
            zlib.write_all(pixels).unwrap();

            let mut data = PNG_SIG.to_vec();
            put_chunk(&mut data, b"IHDR", &ihdr);
            put_chunk(&mut data, b"IDAT", &zlib.finish().unwrap());
            put_chunk(&mut data, b"IEND", &[]);
            data
        };

        assert!(validate_png(&png(1, 1, &[0, 1, 2, 3])));
        assert!(validate_png(&png(
            MAX_DIM,
            MAX_DIM,
            &vec![0; (MAX_DIM as usize * 3 + 1) * MAX_DIM as usize]
        )));
        assert!(!validate_png(&png(MAX_DIM + 1, 1, &[])));
        assert!(!validate_png(&png(1, MAX_DIM + 1, &[])));
        assert!(!validate_png(&png(1, 1, &[0, 1, 2])));
        assert!(!validate_png(&png(1, 1, &[0, 1, 2, 3, 4])));
        assert!(!validate_png(&png(1, 1, &[5, 1, 2, 3])));
        let mut corrupt = png(1, 1, &[0, 1, 2, 3]);
        *corrupt.last_mut().unwrap() ^= 1;
        assert!(!validate_png(&corrupt));
    }
}
