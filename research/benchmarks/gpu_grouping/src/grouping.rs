use rayon::prelude::*;
use talos_core::mesh::canon::{canonicalize_triangle, CanonicalTriangle as Triangle};
use talos_core::mesh::key::vertex_key_from_bits;
use talos_core::mesh::stl::BinaryStl;

fn prefix(t: &Triangle) -> u64 {
    (t.keys[0] >> 48) as u64
}

fn refine(tris: &mut [Triangle]) {
    let compare =
        |a: &Triangle, b: &Triangle| a.keys.cmp(&b.keys).then(a.file_idx.cmp(&b.file_idx));
    if tris.len() <= 8192 {
        for group in tris.chunk_by_mut(|a, b| prefix(a) == prefix(b)) {
            group.sort_unstable_by(compare);
        }
        return;
    }
    if prefix(&tris[0]) == prefix(tris.last().unwrap()) {
        tris.par_sort_unstable_by(compare);
        return;
    }
    let pivot = prefix(&tris[tris.len() / 2]);
    let mut mid = tris.partition_point(|t| prefix(t) < pivot);
    if mid == 0 {
        mid = tris.partition_point(|t| prefix(t) <= pivot);
    }
    let (left, right) = tris.split_at_mut(mid);
    rayon::join(|| refine(left), || refine(right));
}

pub fn unpack(mesh: &BinaryStl, words: &[u32]) -> Vec<Triangle> {
    let (ids, table) = words.split_at(mesh.triangle_count());
    let mut tris: Vec<_> = ids
        .par_iter()
        .map(|&id| {
            let file_idx = id & 0x3fff_ffff;
            let rot = (id >> 30) as u8;
            assert!(rot < 3);
            let mut verts = mesh.vertices[file_idx as usize];
            verts.rotate_left(rot as usize);
            let keys = if table.is_empty() {
                verts.map(vertex_key_from_bits)
            } else {
                std::array::from_fn(|j| {
                    let k = 9 * file_idx as usize + 3 * j;
                    u128::from(table[k])
                        | (u128::from(table[k + 1]) << 32)
                        | (u128::from(table[k + 2]) << 64)
                })
            };
            Triangle {
                keys,
                verts,
                file_idx,
                rot,
            }
        })
        .collect();
    refine(&mut tris);
    tris
}

pub fn cpu_index(mesh: &BinaryStl) -> Vec<Triangle> {
    let mut pairs: Vec<_> = mesh
        .vertices
        .par_iter()
        .enumerate()
        .map(|(i, &verts)| {
            let t = canonicalize_triangle(verts, i as u32);
            (prefix(&t), t.file_idx | (u32::from(t.rot) << 30))
        })
        .collect();
    pairs.par_sort_unstable();
    let ids: Vec<_> = pairs.into_iter().map(|(_, id)| id).collect();
    unpack(mesh, &ids)
}

pub fn check_ranks(mesh: &BinaryStl, words: &[u32]) {
    let mut previous = None;
    for &id in &words[..mesh.triangle_count()] {
        let i = id & 0x3fff_ffff;
        let t = canonicalize_triangle(mesh.vertices[i as usize], i);
        assert_eq!(id >> 30, u32::from(t.rot));
        let next = (prefix(&t), i);
        assert!(previous.is_none_or(|prev| prev < next));
        previous = Some(next);
    }
}
