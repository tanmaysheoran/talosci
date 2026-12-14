//! Binary STL frontend: exact detection, bit-pattern parsing, and verbatim writing
//! (MESH_CODEC_PLAN.md §4).

use crate::error::{Result, TalosError};

pub const STL_HEADER_LEN: usize = 80;
pub const STL_PREAMBLE_LEN: usize = 84;
pub const STL_TRIANGLE_BYTES: usize = 50;

/// Parsed binary STL preserving every bit verbatim (including `-0.0`, NaN payloads, header, trailer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryStl {
    pub header: [u8; STL_HEADER_LEN],
    pub declared_count: u32,
    pub normals: Vec<[u32; 3]>,
    pub vertices: Vec<[[u32; 3]; 3]>,
    pub attrs: Vec<u16>,
    pub trailer: Vec<u8>,
}

impl BinaryStl {
    pub fn triangle_count(&self) -> usize {
        self.vertices.len()
    }

    pub fn byte_len(&self) -> usize {
        STL_PREAMBLE_LEN + self.vertices.len() * STL_TRIANGLE_BYTES + self.trailer.len()
    }

    /// Serialize back into exact binary STL bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.byte_len());
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&self.declared_count.to_le_bytes());
        for i in 0..self.vertices.len() {
            let n = self.normals[i];
            for w in n {
                out.extend_from_slice(&w.to_le_bytes());
            }
            for v in self.vertices[i] {
                for w in v {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            out.extend_from_slice(&self.attrs[i].to_le_bytes());
        }
        out.extend_from_slice(&self.trailer);
        out
    }
}

#[inline]
fn read_u32_le(slice: &[u8]) -> u32 {
    u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

#[inline]
fn read_u16_le(slice: &[u8]) -> u16 {
    u16::from_le_bytes([slice[0], slice[1]])
}

/// Check whether `bytes` satisfies the binary STL size invariant (`size >= 84 && size >= 84 + 50*n`)
/// and return the declared triangle count `n`.
pub fn detect_binary_stl_count(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < STL_PREAMBLE_LEN {
        return None;
    }
    let n = read_u32_le(&bytes[STL_HEADER_LEN..STL_PREAMBLE_LEN]);
    let body_bytes = (n as usize).checked_mul(STL_TRIANGLE_BYTES)?;
    let min_size = STL_PREAMBLE_LEN.checked_add(body_bytes)?;
    if bytes.len() < min_size {
        return None;
    }
    Some(n)
}

/// Parse raw bytes as a binary STL, preserving exact float bit patterns and trailing bytes.
pub fn parse_binary_stl(bytes: &[u8]) -> Result<BinaryStl> {
    let n = detect_binary_stl_count(bytes)
        .ok_or_else(|| TalosError::MeshCodec("input is not a valid binary STL".into()))?;
    let count = n as usize;

    let mut header = [0u8; STL_HEADER_LEN];
    header.copy_from_slice(&bytes[..STL_HEADER_LEN]);

    let mut normals = Vec::with_capacity(count);
    let mut vertices = Vec::with_capacity(count);
    let mut attrs = Vec::with_capacity(count);

    let mut off = STL_PREAMBLE_LEN;
    for _ in 0..count {
        let rec = &bytes[off..off + STL_TRIANGLE_BYTES];
        normals.push([
            read_u32_le(&rec[0..4]),
            read_u32_le(&rec[4..8]),
            read_u32_le(&rec[8..12]),
        ]);
        vertices.push([
            [
                read_u32_le(&rec[12..16]),
                read_u32_le(&rec[16..20]),
                read_u32_le(&rec[20..24]),
            ],
            [
                read_u32_le(&rec[24..28]),
                read_u32_le(&rec[28..32]),
                read_u32_le(&rec[32..36]),
            ],
            [
                read_u32_le(&rec[36..40]),
                read_u32_le(&rec[40..44]),
                read_u32_le(&rec[44..48]),
            ],
        ]);
        attrs.push(read_u16_le(&rec[48..50]));
        off += STL_TRIANGLE_BYTES;
    }
    let trailer = bytes[off..].to_vec();

    Ok(BinaryStl {
        header,
        declared_count: n,
        normals,
        vertices,
        attrs,
        trailer,
    })
}

/// Write a single 50-byte binary STL triangle record into `dst`.
#[inline]
pub fn write_triangle_record(dst: &mut [u8], normal: [u32; 3], verts: [[u32; 3]; 3], attr: u16) {
    debug_assert_eq!(dst.len(), STL_TRIANGLE_BYTES);
    dst[0..4].copy_from_slice(&normal[0].to_le_bytes());
    dst[4..8].copy_from_slice(&normal[1].to_le_bytes());
    dst[8..12].copy_from_slice(&normal[2].to_le_bytes());
    dst[12..16].copy_from_slice(&verts[0][0].to_le_bytes());
    dst[16..20].copy_from_slice(&verts[0][1].to_le_bytes());
    dst[20..24].copy_from_slice(&verts[0][2].to_le_bytes());
    dst[24..28].copy_from_slice(&verts[1][0].to_le_bytes());
    dst[28..32].copy_from_slice(&verts[1][1].to_le_bytes());
    dst[32..36].copy_from_slice(&verts[1][2].to_le_bytes());
    dst[36..40].copy_from_slice(&verts[2][0].to_le_bytes());
    dst[40..44].copy_from_slice(&verts[2][1].to_le_bytes());
    dst[44..48].copy_from_slice(&verts[2][2].to_le_bytes());
    dst[48..50].copy_from_slice(&attr.to_le_bytes());
}

/// Tuple representing a binary STL triangle `(normal, [v0, v1, v2], attr)`.
pub type StlTriInput = ([f32; 3], [[f32; 3]; 3], u16);

/// Build a synthetic binary STL from float vertices (useful in tests & generators).
pub fn build_binary_stl_from_tris(
    header_text: &str,
    tris: &[StlTriInput],
    trailer: &[u8],
) -> Vec<u8> {
    let mut header = [0u8; STL_HEADER_LEN];
    let hb = header_text.as_bytes();
    let copy_len = hb.len().min(STL_HEADER_LEN);
    header[..copy_len].copy_from_slice(&hb[..copy_len]);

    let stl = BinaryStl {
        header,
        declared_count: tris.len() as u32,
        normals: tris
            .iter()
            .map(|(n, _, _)| [n[0].to_bits(), n[1].to_bits(), n[2].to_bits()])
            .collect(),
        vertices: tris
            .iter()
            .map(|(_, v, _)| {
                [
                    [v[0][0].to_bits(), v[0][1].to_bits(), v[0][2].to_bits()],
                    [v[1][0].to_bits(), v[1][1].to_bits(), v[1][2].to_bits()],
                    [v[2][0].to_bits(), v[2][1].to_bits(), v[2][2].to_bits()],
                ]
            })
            .collect(),
        attrs: tris.iter().map(|(_, _, a)| *a).collect(),
        trailer: trailer.to_vec(),
    };
    stl.to_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_stl_solid_header_and_trailer_roundtrip() {
        // Header starts with "solid" — size equation must still recognize valid binary STL!
        let bytes = build_binary_stl_from_tris(
            "solid wing_binary_export",
            &[(
                [0.0, 0.0, 1.0],
                [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                0x1234,
            )],
            b"EXTRA_TRAILER",
        );
        let parsed = parse_binary_stl(&bytes).unwrap();
        assert_eq!(parsed.declared_count, 1);
        assert_eq!(parsed.attrs, vec![0x1234]);
        assert_eq!(parsed.trailer, b"EXTRA_TRAILER");
        assert_eq!(parsed.to_bytes(), bytes);
    }

    #[test]
    fn ascii_stl_rejected_by_size_equation() {
        let ascii = b"solid foo\n  facet normal 0 0 1\n    outer loop\n      vertex 0 0 0\n      vertex 1 0 0\n      vertex 0 1 0\n    endloop\n  endfacet\nendsolid foo\n";
        assert!(parse_binary_stl(ascii).is_err());
    }
}
