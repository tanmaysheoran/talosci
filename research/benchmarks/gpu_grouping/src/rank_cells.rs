use std::ops::Range;

use rayon::prelude::*;
use talos_core::cas::{canon_f32, Hash};
use talos_core::mesh::bits::{byte_shuffle_u32, encode_varint, zigzag_encode_i32};
use talos_core::mesh::canon::{CanonicalTriangle, GEOM_HASH_CONTEXT};
use talos_core::mesh::cell::{EncodedCellGeom, GEOM_MAGIC, GEOM_VERSION};
use talos_core::mesh::key::ord_bits;
use talos_core::mesh::segment::{BOUNDARY_HASH_CONTEXT, MASK, MAX_TRIS, MIN_TRIS};
use talos_core::mesh::stl::BinaryStl;

use crate::codec::{assemble, present, Payload};
use crate::ranked::{corners, Ranks, Vertex};

fn geometry(vertices: &[Vertex], faces: &[[u32; 3]]) -> EncodedCellGeom {
    let mut bytes = Vec::with_capacity(16 + vertices.len() * 12 + faces.len() * 6);
    bytes.extend_from_slice(GEOM_MAGIC);
    bytes.extend_from_slice(&[GEOM_VERSION, 0, 0, 0]);
    encode_varint(vertices.len() as u64, &mut bytes);
    encode_varint(faces.len() as u64, &mut bytes);
    let mut bbox_min = [0.; 3];
    let mut bbox_max = [0.; 3];
    let mut deltas = Vec::with_capacity(vertices.len());
    for axis in 0..3 {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut previous = 0;
        deltas.clear();
        for v in vertices {
            let f = f32::from_bits(v[axis]);
            if f.is_finite() {
                lo = lo.min(f);
                hi = hi.max(f);
            }
            let next = ord_bits(v[axis]);
            deltas.push(zigzag_encode_i32(next.wrapping_sub(previous) as i32));
            previous = next;
        }
        if lo.is_finite() {
            bbox_min[axis] = canon_f32(lo);
            bbox_max[axis] = canon_f32(hi);
        }
        byte_shuffle_u32(&deltas, &mut bytes);
    }
    let mut previous = 0;
    for &[a, _, _] in faces {
        encode_varint(u64::from(a - previous), &mut bytes);
        previous = a;
    }
    for slot in [1, 2] {
        for tri in faces {
            let delta = tri[slot] as i32 - tri[0] as i32;
            encode_varint(zigzag_encode_i32(delta).into(), &mut bytes);
        }
    }
    EncodedCellGeom {
        bytes,
        tri_count: faces.len() as u32,
        vert_count: vertices.len() as u32,
        bbox_min,
        bbox_max,
    }
}

fn scatter(tris: &[CanonicalTriangle]) -> EncodedCellGeom {
    let mut slots = Vec::with_capacity(3 * tris.len());
    for t in tris {
        for key in t.keys {
            slots.push((key << 32) | slots.len() as u128);
        }
    }
    slots.sort_unstable();
    let mut faces = vec![[0; 3]; tris.len()];
    let mut vertices = Vec::new();
    let mut previous = u128::MAX;
    for record in slots {
        let slot = record as u32 as usize;
        let key = record >> 32;
        if key != previous {
            vertices.push(tris[slot / 3].verts[slot % 3]);
            previous = key;
        }
        faces[slot / 3][slot % 3] = vertices.len() as u32 - 1;
    }
    geometry(&vertices, &faces)
}

struct Bitmap {
    present: Vec<u64>,
    base: Vec<u32>,
    touched: Vec<usize>,
    vertices: Vec<Vertex>,
    faces: Vec<[u32; 3]>,
}

impl Bitmap {
    fn new(count: usize) -> Self {
        let len = count.div_ceil(64);
        Self {
            present: vec![0; len],
            base: vec![0; len],
            touched: Vec::new(),
            vertices: Vec::new(),
            faces: Vec::new(),
        }
    }

    fn cell(&mut self, dictionary: &[Vertex], keys: &[u64]) -> EncodedCellGeom {
        self.vertices.clear();
        self.faces.clear();
        for &k in keys {
            for r in corners(k) {
                let mask = &mut self.present[r >> 6];
                if *mask == 0 {
                    self.touched.push(r >> 6);
                }
                *mask |= 1 << (r & 63);
            }
        }
        self.touched.sort_unstable();
        for &word in &self.touched {
            self.base[word] = self.vertices.len() as u32;
            let mut bits = self.present[word];
            while bits != 0 {
                self.vertices
                    .push(dictionary[64 * word + bits.trailing_zeros() as usize]);
                bits &= bits - 1;
            }
        }
        for &k in keys {
            self.faces.push(corners(k).map(|r| {
                let before = (1u64 << (r & 63)) - 1;
                self.base[r >> 6] + (self.present[r >> 6] & before).count_ones()
            }));
        }
        for word in self.touched.drain(..) {
            self.present[word] = 0;
        }
        geometry(&self.vertices, &self.faces)
    }
}

pub enum View<'a> {
    Ranked(&'a Ranks),
    Direct(&'a [CanonicalTriangle]),
}

impl View<'_> {
    fn anchor(&self, i: usize) -> Vertex {
        match self {
            Self::Ranked(r) => r.vertices[(r.keys[i] >> 42) as usize],
            Self::Direct(t) => t[i].verts[0],
        }
    }

    fn id(&self, i: usize) -> (u32, u8) {
        match self {
            Self::Ranked(r) => (r.ids[i] >> 2, (r.ids[i] & 3) as u8),
            Self::Direct(t) => (t[i].file_idx, t[i].rot),
        }
    }

    fn geometry_hash(&self, n: usize) -> Hash {
        let mut hasher = blake3::Hasher::new_derive_key(GEOM_HASH_CONTEXT);
        let mut block = Vec::with_capacity(1024);
        for i in 0..n {
            let tri = match self {
                Self::Ranked(r) => corners(r.keys[i]).map(|v| r.vertices[v]),
                Self::Direct(t) => t[i].verts,
            };
            block.push(tri.map(|v| v.map(u32::to_le)));
            if block.len() == 1024 {
                hasher.update(bytemuck::cast_slice(&block));
                block.clear();
            }
        }
        hasher.update(bytemuck::cast_slice(&block));
        Hash(*hasher.finalize().as_bytes())
    }

    pub fn ranges(&self, n: usize) -> Vec<Range<usize>> {
        let seed = blake3::Hasher::new_derive_key(BOUNDARY_HASH_CONTEXT);
        let boundary = |v: Vertex| {
            let raw = v.map(|x| ord_bits(x).to_le());
            let digest = seed.clone().update(bytemuck::bytes_of(&raw)).finalize();
            u64::from_le_bytes(digest.as_bytes()[..8].try_into().unwrap()) & MASK == 0
        };
        let mut cells = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i < n {
            let anchor = self.anchor(i);
            let mut end = i + 1;
            while end < n && self.anchor(end) == anchor {
                end += 1;
            }
            if (start < i && end - start > MAX_TRIS) || (i - start >= MIN_TRIS && boundary(anchor))
            {
                cells.push(start..i);
                start = i;
            }
            if end - i > MAX_TRIS {
                while end - start >= MAX_TRIS {
                    cells.push(start..start + MAX_TRIS);
                    start += MAX_TRIS;
                }
            }
            i = end;
        }
        if start < n {
            cells.push(start..n);
        }
        cells
    }

    pub fn encode(&self, mesh: &BinaryStl, predictor: u8) -> Payload {
        let n = mesh.triangle_count();
        let (hash, ranges) = rayon::join(|| self.geometry_hash(n), || self.ranges(n));
        let count = match self {
            Self::Ranked(r) => r.vertices.len(),
            Self::Direct(_) => 0,
        };
        let cells = ranges
            .into_par_iter()
            .map_init(
                || Bitmap::new(count),
                |bitmap, range| {
                    let geometry = match self {
                        Self::Ranked(r) => bitmap.cell(&r.vertices, &r.keys[range.clone()]),
                        Self::Direct(t) => scatter(&t[range.clone()]),
                    };
                    present(
                        mesh,
                        geometry,
                        predictor,
                        range.start,
                        range.map(|i| self.id(i)),
                    )
                },
            )
            .collect();
        assemble(mesh, hash, predictor, cells)
    }
}
