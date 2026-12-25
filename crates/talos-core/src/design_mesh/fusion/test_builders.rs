use std::io::Write;

use flate2::write::{DeflateEncoder, ZlibEncoder};
use flate2::Compression;

use crate::formats::container::compression::crc32;

pub(super) const M_STORED: u16 = 0;
pub(super) const M_DEFLATE: u16 = 8;
pub(super) const M_ZSTD: u16 = 93;

pub(super) fn build_zip(entries: &[(&str, &[u8], u16)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, data, method) in entries {
        let packed = match method {
            M_STORED => data.to_vec(),
            M_DEFLATE => {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                enc.finish().unwrap()
            }
            M_ZSTD => zstd::encode_all(data, 3).unwrap(),
            other => panic!("unsupported test method {other}"),
        };
        let nb = name.as_bytes();
        let (sum, off) = (crc32(data), out.len() as u32);
        let (plen, dlen, nlen) = (packed.len() as u32, data.len() as u32, nb.len() as u16);
        out.extend_from_slice(b"PK\x03\x04");
        for v in [20u16, 0, method] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0u32, sum, plen, dlen] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [nlen, 0u16] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(nb);
        out.extend_from_slice(&packed);
        cd.extend_from_slice(b"PK\x01\x02");
        for v in [20u16, 20, 0, method] {
            cd.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0u32, sum, plen, dlen] {
            cd.extend_from_slice(&v.to_le_bytes());
        }
        cd.extend_from_slice(&nlen.to_le_bytes());
        cd.extend_from_slice(&[0u8; 12]);
        cd.extend_from_slice(&off.to_le_bytes());
        cd.extend_from_slice(nb);
    }
    let cd_off = out.len() as u32;
    let cd_len = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

pub(super) fn make_png(rgb: [u8; 3]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk = |buf: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]| {
        buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = buf.len();
        buf.extend_from_slice(kind);
        buf.extend_from_slice(payload);
        let c = crc32(&buf[start..]);
        buf.extend_from_slice(&c.to_be_bytes());
    };
    chunk(&mut png, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&[0, rgb[0], rgb[1], rgb[2]]).unwrap();
    chunk(&mut png, b"IDAT", &enc.finish().unwrap());
    chunk(&mut png, b"IEND", &[]);
    png
}

pub(super) struct Sab {
    width: usize,
    recs: Vec<Vec<u8>>,
}

impl Sab {
    pub(super) fn new(width: usize) -> Self {
        Self {
            width,
            recs: Vec::new(),
        }
    }

    pub(super) fn rec(&mut self, bytes: Vec<u8>) -> i64 {
        let id = self.recs.len() as i64;
        self.recs.push(bytes);
        id
    }

    fn put_tag_str(b: &mut Vec<u8>, tag: u8, s: &str) {
        b.push(tag);
        b.push(s.len() as u8);
        b.extend_from_slice(s.as_bytes());
    }

    pub(super) fn put_ident(b: &mut Vec<u8>, s: &str) {
        Self::put_tag_str(b, 0x14, s);
    }

    pub(super) fn put_sub(b: &mut Vec<u8>, s: &str) {
        Self::put_tag_str(b, 0x15, s);
    }

    pub(super) fn put_enum(b: &mut Vec<u8>, s: &str) {
        Self::put_tag_str(b, 0x13, s);
    }

    pub(super) fn put_f64(b: &mut Vec<u8>, v: f64) {
        b.push(0x06);
        b.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn put_vec(b: &mut Vec<u8>, tag: u8, v: [f64; 3]) {
        b.push(tag);
        for c in v {
            b.extend_from_slice(&c.to_le_bytes());
        }
    }

    pub(super) fn put_ref(&self, b: &mut Vec<u8>, r: i64) {
        b.push(0x0c);
        if self.width == 8 {
            b.extend_from_slice(&r.to_le_bytes());
        } else {
            b.extend_from_slice(&(r as i32).to_le_bytes());
        }
    }

    pub(super) fn start(&self, kind: &str) -> Vec<u8> {
        let mut b = Vec::new();
        Self::put_ident(&mut b, kind);
        b
    }

    pub(super) fn point(&mut self, p: [f64; 3]) -> i64 {
        let mut b = self.start("point");
        self.put_ref(&mut b, -1);
        Self::put_vec(&mut b, 0x10, p);
        self.rec(b)
    }

    fn refs_rec(&mut self, kind: &str, refs: &[i64]) -> i64 {
        let mut b = self.start(kind);
        for &r in refs {
            self.put_ref(&mut b, r);
        }
        self.rec(b)
    }

    pub(super) fn vertex(&mut self, pt: i64) -> i64 {
        self.refs_rec("vertex", &[-1, -1, pt])
    }

    pub(super) fn plane(&mut self, p: [f64; 3], n: [f64; 3]) -> i64 {
        let mut b = self.start("plane-surface");
        self.put_ref(&mut b, -1);
        Self::put_vec(&mut b, 0x10, p);
        Self::put_vec(&mut b, 0x11, n);
        self.rec(b)
    }

    pub(super) fn straight(&mut self, p: [f64; 3], d: [f64; 3]) -> i64 {
        let mut b = self.start("straight-curve");
        self.put_ref(&mut b, -1);
        Self::put_vec(&mut b, 0x10, p);
        Self::put_vec(&mut b, 0x11, d);
        self.rec(b)
    }

    pub(super) fn ellipse(&mut self, c: [f64; 3], n: [f64; 3], maj: [f64; 3], ratio: f64) -> i64 {
        let mut b = self.start("ellipse-curve");
        self.put_ref(&mut b, -1);
        Self::put_vec(&mut b, 0x10, c);
        Self::put_vec(&mut b, 0x11, n);
        Self::put_vec(&mut b, 0x11, maj);
        Self::put_f64(&mut b, ratio);
        self.rec(b)
    }

    pub(super) fn edge(&mut self, v0: i64, v1: i64, curve: i64) -> i64 {
        let mut b = self.start("edge");
        for r in [-1, v0, v1, -1, curve] {
            self.put_ref(&mut b, r);
        }
        Self::put_enum(&mut b, "forward");
        self.rec(b)
    }

    pub(super) fn coedge(&mut self, next: i64, edge: i64) -> i64 {
        let mut b = self.start("coedge");
        for r in [-1, next, -1, -1, edge] {
            self.put_ref(&mut b, r);
        }
        Self::put_enum(&mut b, "forward");
        self.rec(b)
    }

    pub(super) fn set_coedge_next(&mut self, id: i64, next: i64) {
        let bytes = &mut self.recs[id as usize];
        let pos = 2 + "coedge".len() + 1 + self.width + 1;
        if self.width == 8 {
            bytes[pos..pos + 8].copy_from_slice(&next.to_le_bytes());
        } else {
            bytes[pos..pos + 4].copy_from_slice(&(next as i32).to_le_bytes());
        }
    }

    pub(super) fn add_ring(&mut self, pts: &[[f64; 3]]) -> i64 {
        let verts: Vec<i64> = pts
            .iter()
            .map(|&p| {
                let pt = self.point(p);
                self.vertex(pt)
            })
            .collect();
        let mut ces = Vec::new();
        for i in 0..pts.len() {
            let j = (i + 1) % pts.len();
            let d = [
                pts[j][0] - pts[i][0],
                pts[j][1] - pts[i][1],
                pts[j][2] - pts[i][2],
            ];
            let c = self.straight(pts[i], d);
            let e = self.edge(verts[i], verts[j], c);
            ces.push(self.coedge(-1, e));
        }
        for i in 0..ces.len() {
            self.set_coedge_next(ces[i], ces[(i + 1) % ces.len()]);
        }
        ces[0]
    }

    pub(super) fn loop_rec(&mut self, next: i64, first_ce: i64) -> i64 {
        self.refs_rec("loop", &[-1, next, first_ce, -1])
    }

    pub(super) fn face(&mut self, attrib: i64, next: i64, lp: i64, surf: i64, sense: &str) -> i64 {
        let mut b = self.start("face");
        for r in [attrib, next, lp, -1, -1, surf] {
            self.put_ref(&mut b, r);
        }
        Self::put_enum(&mut b, sense);
        self.rec(b)
    }

    pub(super) fn shell(&mut self, first_face: i64) -> i64 {
        self.refs_rec("shell", &[-1, -1, -1, first_face])
    }

    pub(super) fn lump(&mut self, shell: i64) -> i64 {
        self.refs_rec("lump", &[-1, -1, shell, -1])
    }

    pub(super) fn body(&mut self, attrib: i64, lump: i64, xform: i64) -> i64 {
        self.refs_rec("body", &[attrib, lump, -1, xform])
    }

    pub(super) fn finish(self, unit_scale: f64) -> Vec<u8> {
        let mut out = if self.width == 8 {
            b"ASM BinaryFile8".to_vec()
        } else {
            b"ASM BinaryFile4".to_vec()
        };
        let put_h = |buf: &mut Vec<u8>, v: i64| {
            if self.width == 8 {
                buf.extend_from_slice(&v.to_le_bytes());
            } else {
                buf.extend_from_slice(&(v as i32).to_le_bytes());
            }
        };
        for v in [22700, self.recs.len() as i64, self.recs.len() as i64, 0] {
            put_h(&mut out, v);
        }
        for s in ["Neut", "ASM 227.5.0", "2026-12-25"] {
            Self::put_tag_str(&mut out, 0x07, s);
        }
        for f in [unit_scale, 1e-6, 1e-10] {
            Self::put_f64(&mut out, f);
        }
        for r in self.recs {
            out.extend_from_slice(&r);
            out.push(0x0f);
        }
        out.extend_from_slice(b"\x07\x0fEnd-of-ASM-data");
        out
    }
}

pub(super) fn build_box_sab(width: usize, dx: f64) -> Vec<u8> {
    let mut s = Sab::new(width);
    let c = [
        [dx, 0.0, 0.0],
        [dx + 2.0, 0.0, 0.0],
        [dx + 2.0, 3.0, 0.0],
        [dx, 3.0, 0.0],
        [dx, 0.0, 4.0],
        [dx + 2.0, 0.0, 4.0],
        [dx + 2.0, 3.0, 4.0],
        [dx, 3.0, 4.0],
    ];
    let defs: [([usize; 4], [f64; 3]); 6] = [
        ([0, 3, 2, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([2, 3, 7, 6], [0.0, 1.0, 0.0]),
        ([0, 4, 7, 3], [-1.0, 0.0, 0.0]),
        ([1, 2, 6, 5], [1.0, 0.0, 0.0]),
    ];
    let mut next = -1;
    for (idx, norm) in defs.into_iter().rev() {
        let ce = s.add_ring(&idx.map(|k| c[k]));
        let lp = s.loop_rec(-1, ce);
        let pl = s.plane(c[idx[0]], norm);
        next = s.face(-1, next, lp, pl, "forward");
    }
    let sh = s.shell(next);
    let lump = s.lump(sh);
    s.body(-1, lump, -1);
    s.finish(10.0)
}

pub(super) fn wrap_f3d(sab: &[u8], method: u16) -> Vec<u8> {
    let meta =
        b"\x06\0\0\0Design\x09\0\0\0Component\0\0\0\0$\0\0\x0012345678-1234-1234-1234-1234567890ab";
    build_zip(&[
        ("Manifest.dat", b"FusionDocType", method),
        ("Design/MetaStream.dat", meta, method),
        ("Design/BulkStream.dat", b"AssetSettings", method),
        (
            "FusionAssetName[Active]/Breps.BlobParts/part.smb",
            sab,
            method,
        ),
    ])
}
