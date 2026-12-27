use libloading::Library;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::path::Path;
use talos_core::mesh::canon::CanonicalTriangle;
use talos_core::mesh::key::vertex_key_from_bits;
use talos_core::mesh::stl::BinaryStl;

pub type Vertex = [u32; 3];
const LIMIT: usize = 1 << 21;
const MASK: u64 = LIMIT as u64 - 1;

pub fn corners(key: u64) -> [usize; 3] {
    [
        (key >> 42) as usize,
        ((key >> 21) & MASK) as usize,
        (key & MASK) as usize,
    ]
}

pub struct Ranks {
    pub vertices: Vec<Vertex>,
    pub keys: Vec<u64>,
    pub ids: Vec<u32>,
}

fn pack(a: u32, b: u32, c: u32) -> u64 {
    (u64::from(a) << 42) | (u64::from(b) << 21) | u64::from(c)
}

impl Ranks {
    pub fn cpu(mesh: &BinaryStl) -> Self {
        let n = mesh.triangle_count();
        assert!((1..=4_000_000).contains(&n));
        let mut map = FxHashMap::default();
        map.reserve(n / 2);
        let mut unique = Vec::with_capacity(n / 2);
        let mut slots = Vec::with_capacity(n);
        for tri in &mesh.vertices {
            slots.push(tri.map(|v| {
                *map.entry(v).or_insert_with(|| {
                    let id = unique.len() as u32;
                    unique.push(v);
                    id
                })
            }));
        }
        assert!(unique.len() <= LIMIT);
        drop(map);
        let mut order: Vec<_> = unique
            .par_iter()
            .enumerate()
            .map(|(i, &v)| (vertex_key_from_bits(v) << 32) | i as u128)
            .collect();
        order.par_sort_unstable();
        let mut inverse = vec![0u32; unique.len()];
        let mut vertices = Vec::with_capacity(unique.len());
        for key in order {
            let id = key as u32 as usize;
            inverse[id] = vertices.len() as u32;
            vertices.push(unique[id]);
        }
        let mut faces: Vec<u128> = slots
            .into_par_iter()
            .enumerate()
            .map(|(i, s)| {
                let [a, b, c] = s.map(|id| inverse[id as usize]);
                let (key, rot) = [(pack(a, b, c), 0), (pack(b, c, a), 1), (pack(c, a, b), 2)]
                    .into_iter()
                    .min()
                    .unwrap();
                (u128::from(key) << 32) | ((i as u128) << 2) | rot
            })
            .collect();
        faces.par_sort_unstable();
        let (keys, ids) = faces
            .into_iter()
            .map(|f| ((f >> 32) as u64, f as u32))
            .unzip();
        Self {
            vertices,
            keys,
            ids,
        }
    }

    pub fn verify(&self, sorted: &[CanonicalTriangle]) {
        assert_eq!(self.keys.len(), sorted.len());
        assert_eq!(self.ids.len(), sorted.len());
        assert!(self
            .vertices
            .windows(2)
            .all(|v| vertex_key_from_bits(v[0]) < vertex_key_from_bits(v[1])));
        for (i, tri) in sorted.iter().enumerate() {
            assert_eq!(self.ids[i] >> 2, tri.file_idx);
            assert_eq!(self.ids[i] & 3, u32::from(tri.rot));
            assert_eq!(corners(self.keys[i]).map(|j| self.vertices[j]), tri.verts);
        }
    }
}

type Rank = unsafe extern "C" fn(
    *const Vertex,
    i32,
    *mut Vertex,
    *mut u64,
    *mut u32,
    *mut u32,
    *mut f32,
) -> i32;

pub struct Cuda(Library);

impl Cuda {
    pub fn open(path: &Path) -> Self {
        assert!(path.is_absolute() && path.is_file());
        Self(unsafe { Library::new(path) }.unwrap())
    }

    pub fn compute(&self, mesh: &BinaryStl) -> (Ranks, [f32; 4]) {
        let n = mesh.triangle_count();
        assert!((1..=4_000_000).contains(&n));
        let mut vertices = vec![[0; 3]; 3 * n];
        let mut keys = vec![0; n];
        let mut ids = vec![0; n];
        let mut count = 0;
        let mut times = [0.; 4];
        let rank = unsafe { self.0.get::<Rank>(b"rank_mesh_v1") }.unwrap();
        let result = unsafe {
            rank(
                mesh.vertices.as_ptr().cast(),
                n as i32,
                vertices.as_mut_ptr(),
                keys.as_mut_ptr(),
                ids.as_mut_ptr(),
                &mut count,
                times.as_mut_ptr(),
            )
        };
        assert_eq!(result, 0, "CUDA ranking failed");
        assert!((1..=LIMIT.min(3 * n)).contains(&(count as usize)));
        vertices.truncate(count as usize);
        (
            Ranks {
                vertices,
                keys,
                ids,
            },
            times,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_ranks_preserve_all_63_bits() {
        let max = MASK as u32;
        for v in [0, 1, 1023, 1024, 2047, 2048, max - 1, max] {
            let key = pack(max - v, v, max);
            assert_eq!(corners(key), [(max - v) as usize, v as usize, max as usize]);
        }
        assert_eq!(pack(max, max, max), i64::MAX as u64);
        assert!(pack(0, max, max) < pack(1, 0, 0));
        assert!(pack(0, 0, max) < pack(0, 1, 0));
    }
}
