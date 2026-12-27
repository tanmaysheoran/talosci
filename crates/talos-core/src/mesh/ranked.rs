use std::ops::Range;
use std::sync::OnceLock;

use libloading::Library;

use super::canon::{is_canonical_rotation, unrotate_triangle, CanonicalTriangle};
use super::cell::{encode_indexed, EncodedCellGeom};
use super::key::vertex_key_from_bits;
use super::stl::BinaryStl;
use crate::cas::ChunkSource;
use crate::repo::config::GpuBackend;

type Vertex = [u32; 3];
type Rank = unsafe extern "C" fn(
    *const Vertex,
    i32,
    *mut Vertex,
    *mut u64,
    *mut u32,
    *mut u32,
    *mut f32,
) -> i32;

const LIMIT: usize = 1 << 21;

struct Plugin(Option<(Library, Rank)>);

impl Plugin {
    fn open(variable: &'static str, symbol: &[u8]) -> Option<Self> {
        let path = crate::gpu::configured(variable)?;
        let loaded = crate::gpu::load(&path).and_then(|library| {
            let entry = *unsafe { library.get::<Rank>(symbol) }.ok()?;
            Some((library, entry))
        });
        Some(Self(loaded))
    }

    fn compute(&self, mesh: &BinaryStl) -> Option<(Vec<CanonicalTriangle>, Ranks)> {
        let (_, entry) = self.0.as_ref()?;
        let n = mesh.triangle_count();
        let mut vertices = vec![[0; 3]; 3 * n];
        let mut keys = vec![0; n];
        let mut ids = vec![0; n];
        let mut count = 0;
        let mut times = [0.; 4];
        let status = unsafe {
            entry(
                mesh.vertices.as_ptr().cast(),
                n as i32,
                vertices.as_mut_ptr(),
                keys.as_mut_ptr(),
                ids.as_mut_ptr(),
                &mut count,
                times.as_mut_ptr(),
            )
        };
        if status != 0 || !(1..=LIMIT.min(3 * n)).contains(&(count as usize)) {
            return None;
        }
        vertices.truncate(count as usize);
        let ranks = Ranks { vertices, keys };
        let triangles = ranks.validate(&mesh.vertices, &ids)?;
        Some((triangles, ranks))
    }
}

pub(super) fn rank<S: ChunkSource + ?Sized>(
    source: &S,
    mesh: &BinaryStl,
) -> Option<(Vec<CanonicalTriangle>, Ranks)> {
    static CUDA: OnceLock<Option<Plugin>> = OnceLock::new();
    static VULKAN: OnceLock<Option<Plugin>> = OnceLock::new();
    if source.gpu_preference() != Some(true)
        || !(1..=4_000_000).contains(&mesh.triangle_count())
        || cfg!(target_endian = "big")
    {
        return None;
    }
    let plugin = match source.gpu_backend() {
        GpuBackend::Cuda => CUDA.get_or_init(|| Plugin::open("TALOS_STL_CUDA", b"rank_mesh_v1\0")),
        GpuBackend::Vulkan => {
            VULKAN.get_or_init(|| Plugin::open("TALOS_STL_VULKAN", b"talos_stl_vulkan_v1\0"))
        }
    }
    .as_ref()?;
    let result = plugin.compute(mesh);
    crate::gpu::record_stl(result.is_some());
    result
}

fn corners(key: u64) -> [usize; 3] {
    let mask = LIMIT as u64 - 1;
    [
        (key >> 42) as usize,
        ((key >> 21) & mask) as usize,
        (key & mask) as usize,
    ]
}

pub(super) struct Ranks {
    vertices: Vec<Vertex>,
    keys: Vec<u64>,
}

impl Ranks {
    fn validate(&self, input: &[[Vertex; 3]], ids: &[u32]) -> Option<Vec<CanonicalTriangle>> {
        if self.keys.len() != input.len() || ids.len() != input.len() {
            return None;
        }
        let morton: Vec<_> = self
            .vertices
            .iter()
            .copied()
            .map(vertex_key_from_bits)
            .collect();
        if morton.windows(2).any(|pair| pair[0] >= pair[1]) {
            return None;
        }
        let mut seen = vec![false; input.len()];
        let mut previous = None;
        let mut triangles = Vec::with_capacity(input.len());
        for (&key, &id) in self.keys.iter().zip(ids) {
            let file_idx = id >> 2;
            let i = file_idx as usize;
            let rot = (id & 3) as u8;
            let indices = corners(key);
            if rot > 2
                || *seen.get(i)?
                || indices.iter().any(|&r| r >= morton.len())
                || previous >= Some((key, file_idx))
            {
                return None;
            }
            let keys = indices.map(|r| morton[r]);
            let verts = indices.map(|r| self.vertices[r]);
            if !is_canonical_rotation(keys)
                || (rot != 0 && indices == [indices[0]; 3])
                || unrotate_triangle(verts, rot) != input[i]
            {
                return None;
            }
            triangles.push(CanonicalTriangle {
                verts,
                keys,
                rot,
                file_idx,
            });
            previous = Some((key, file_idx));
            seen[i] = true;
        }
        Some(triangles)
    }

    pub(super) fn bitmap(&self) -> Bitmap {
        let words = self.vertices.len().div_ceil(64);
        Bitmap {
            present: vec![0; words],
            base: vec![0; words],
            touched: Vec::new(),
            vertices: Vec::new(),
            faces: Vec::new(),
        }
    }
}

pub(super) struct Bitmap {
    present: Vec<u64>,
    base: Vec<u32>,
    touched: Vec<usize>,
    vertices: Vec<Vertex>,
    faces: Vec<[u32; 3]>,
}

impl Bitmap {
    pub(super) fn cell(&mut self, ranks: &Ranks, range: Range<usize>) -> EncodedCellGeom {
        let keys = &ranks.keys[range];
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
                    .push(ranks.vertices[64 * word + bits.trailing_zeros() as usize]);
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
        encode_indexed(self.vertices.iter().copied(), &self.faces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::canon::canonicalize_triangle;
    use crate::mesh::cell::encode_cell_geom;

    #[test]
    fn malformed_rank_results_are_rejected_before_encoding() {
        let a = [0; 3];
        let b = [1; 3];
        let input = [[a, a, a], [b, a, a], [b, a, a]];
        let mut ranks = Ranks {
            vertices: vec![a, b],
            keys: vec![0, 1, 1],
        };
        let ids = [0, 5, 9];
        assert!(ranks.validate(&input, &ids).is_some());
        for invalid in [
            [1, 5, 9],
            [0, 6, 9],
            [0, 7, 9],
            [0, 5, 5],
            [0, 9, 5],
            [0, 5, 13],
        ] {
            assert!(ranks.validate(&input, &invalid).is_none());
        }
        for key in [0, 2, 1 << 42, 1 << 63] {
            ranks.keys[2] = key;
            assert!(ranks.validate(&input, &ids).is_none());
        }
        ranks.keys[2] = 1;
        ranks.vertices.reverse();
        assert!(ranks.validate(&input, &ids).is_none());
    }

    #[test]
    fn local_numbers_match_the_cpu_across_word_and_cell_boundaries() {
        let mut vertices: Vec<_> = (0..132).map(|i| [i, i << 16, i]).collect();
        vertices.extend([[u32::MAX; 3], [0x8000_0000; 3], [0x7fc0_abcd; 3]]);
        vertices.sort_by_key(|&v| vertex_key_from_bits(v));
        let triples = [
            [0, 64, 63],
            [0, 134, 1],
            [1, 1, 1],
            [63, 65, 129],
            [64, 130, 65],
        ];
        let keys = triples
            .iter()
            .map(|&[a, b, c]| (a << 42) | (b << 21) | c)
            .collect();
        let input = triples.map(|t| t.map(|r| vertices[r as usize]));
        let ranks = Ranks { vertices, keys };
        let sorted = ranks.validate(&input, &[0, 4, 8, 12, 16]).unwrap();
        let mut bitmap = ranks.bitmap();
        for range in [0..2, 2..5, 0..5] {
            let expected: Vec<_> = range
                .clone()
                .map(|i| canonicalize_triangle(input[i], i as u32))
                .collect();
            assert_eq!(&sorted[range.clone()], expected);
            let a = encode_cell_geom(&expected).unwrap();
            let b = bitmap.cell(&ranks, range);
            assert_eq!(a.bytes, b.bytes);
            assert_eq!(a.bbox_min, b.bbox_min);
            assert_eq!(a.bbox_max, b.bbox_max);
        }
    }
}
