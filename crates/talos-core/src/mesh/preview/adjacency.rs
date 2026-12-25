use rayon::prelude::*;

const SORT_BLOCK: usize = 8192;

pub(super) struct Adjacency {
    offsets: Vec<u32>,
    faces: Vec<u32>,
    neighbors: Vec<u32>,
}

impl Adjacency {
    pub(super) fn build(vertex_count: usize, faces: &[[u32; 3]]) -> Self {
        let mut offsets = vec![0u32; vertex_count + 1];
        for &v in faces.iter().flatten() {
            offsets[v as usize + 1] += 1;
        }
        for v in 0..vertex_count {
            offsets[v + 1] += offsets[v];
        }
        let mut cursor = offsets[..vertex_count].to_vec();
        let mut star = vec![0u32; faces.len() * 3];
        let mut neighbors = vec![0u32; faces.len() * 6];
        for (index, &[a, b, c]) in faces.iter().enumerate() {
            for (v, x, y) in [(a, b, c), (b, c, a), (c, a, b)] {
                let at = cursor[v as usize] as usize;
                cursor[v as usize] += 1;
                star[at] = index as u32;
                neighbors[2 * at] = x;
                neighbors[2 * at + 1] = y;
            }
        }
        sort_neighbors(&offsets, &mut neighbors);
        Self {
            offsets,
            faces: star,
            neighbors,
        }
    }

    pub(super) fn faces(&self, v: u32) -> &[u32] {
        let v = v as usize;
        &self.faces[self.offsets[v] as usize..self.offsets[v + 1] as usize]
    }

    pub(super) fn neighbors(&self, v: u32) -> &[u32] {
        let v = v as usize;
        &self.neighbors[2 * self.offsets[v] as usize..2 * self.offsets[v + 1] as usize]
    }

    pub(super) fn valence(&self, v: u32) -> usize {
        self.faces(v).len()
    }

    pub(super) fn smaller_star(&self, a: u32, b: u32) -> (u32, u32) {
        if self.valence(a) <= self.valence(b) {
            (a, b)
        } else {
            (b, a)
        }
    }

    pub(super) fn edge_faces(&self, a: u32, b: u32) -> usize {
        let (near, far) = self.smaller_star(a, b);
        let list = self.neighbors(near);
        let start = list.partition_point(|&n| n < far);
        list[start..].partition_point(|&n| n == far)
    }
}

fn sort_neighbors(offsets: &[u32], neighbors: &mut [u32]) {
    let vertex_count = offsets.len() - 1;
    let mut blocks = Vec::with_capacity(vertex_count / SORT_BLOCK + 1);
    let mut rest = neighbors;
    for start in (0..vertex_count).step_by(SORT_BLOCK) {
        let end = (start + SORT_BLOCK).min(vertex_count);
        let len = 2 * (offsets[end] - offsets[start]) as usize;
        let (block, tail) = rest.split_at_mut(len);
        blocks.push((&offsets[start..=end], block));
        rest = tail;
    }
    blocks.into_par_iter().for_each(|(range, mut block)| {
        for pair in range.windows(2) {
            let (own, tail) = block.split_at_mut(2 * (pair[1] - pair[0]) as usize);
            own.sort_unstable();
            block = tail;
        }
    });
}
