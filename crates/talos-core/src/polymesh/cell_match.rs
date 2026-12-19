//! Cell matching from an injective face map.
//!
//! The scatter of face endpoints into cells and the injective reuse check stay serial. On the
//! Rayon pool, baseline face endpoints are gathered in bounded batches of `CHUNK` faces (8 bytes
//! each), and per-cell eligibility, degree filtering and final classification run in chunks of
//! `CHUNK` cells with their own counts, reading only immutable inputs and bitsets. No per-cell
//! buffer is added, and no result depends on the number of workers.

use rayon::prelude::*;

use super::foam::{Bits, Incidence, NONE};
use super::precision::Histogram;

const UNSET: u32 = u32::MAX - 1;
// Faces per endpoint batch and cells per task. A one-thread pool, or at most one chunk, runs
// the serial loops; tests use a tiny chunk so that small fixtures take the parallel paths.
const CHUNK: usize = if cfg!(test) { 4 } else { 1 << 16 };

#[derive(Default, Debug, PartialEq, Eq)]
pub struct CellStats {
    pub eligible: usize,
    pub no_match: usize,
    pub ambiguous: usize,
    pub reused_candidates: usize,
    pub matched: usize,
    pub same_index: usize,
    pub separation: Histogram,
}

impl CellStats {
    /// Add a task's counts. Sums do not depend on how the work was split.
    fn merged(mut self, other: Self) -> Self {
        let CellStats {
            eligible,
            no_match,
            ambiguous,
            reused_candidates,
            matched,
            same_index,
            separation,
        } = other;
        self.eligible += eligible;
        self.no_match += no_match;
        self.ambiguous += ambiguous;
        self.reused_candidates += reused_candidates;
        self.matched += matched;
        self.same_index += same_index;
        for (sum, count) in self.separation.iter_mut().zip(separation) {
            *sum += count;
        }
        self
    }
}

fn parallel(len: usize) -> bool {
    len > CHUNK && rayon::current_num_threads() > 1
}

/// Visit every cell with its map entry, summing one set of counts per chunk of cells.
fn for_cells(
    cell_map: &mut [u32],
    visit: impl Fn(usize, &mut u32, &mut CellStats) + Sync,
) -> CellStats {
    let task = |(index, chunk): (usize, &mut [u32])| {
        let mut stats = CellStats::default();
        for (offset, slot) in chunk.iter_mut().enumerate() {
            visit(index * CHUNK + offset, slot, &mut stats);
        }
        stats
    };
    if parallel(cell_map.len()) {
        cell_map
            .par_chunks_mut(CHUNK)
            .enumerate()
            .map(task)
            .reduce(CellStats::default, CellStats::merged)
    } else {
        cell_map
            .chunks_mut(CHUNK)
            .enumerate()
            .map(task)
            .fold(CellStats::default(), CellStats::merged)
    }
}

fn intersect(candidates: &mut [u32; 2], endpoints: [u32; 2]) {
    if candidates[0] == UNSET {
        *candidates = endpoints;
    } else {
        for candidate in candidates {
            if !endpoints.contains(candidate) {
                *candidate = NONE;
            }
        }
    }
}

pub fn match_cells(
    base: &Incidence,
    target: &Incidence,
    face_map: &[u32],
    face_classes: &[u8],
) -> (Vec<u32>, CellStats) {
    match_impl(base, target, face_map, Some(face_classes))
}

pub(super) fn match_cell_ids(
    base: &Incidence,
    target: &Incidence,
    face_map: &[u32],
) -> (Vec<u32>, CellStats) {
    match_impl(base, target, face_map, None)
}

fn match_impl(
    base: &Incidence,
    target: &Incidence,
    face_map: &[u32],
    face_classes: Option<&[u8]>,
) -> (Vec<u32>, CellStats) {
    let mut timing = super::profile::Timer::start();
    let mut candidates = vec![[UNSET, UNSET]; target.degree.len()];
    let mut missing_face = Bits::new(target.degree.len());
    let mut separation = face_classes.map(|_| vec![0_u8; target.degree.len()]);
    // Baseline endpoints are random reads when faces are renumbered, so they are gathered on
    // the pool one bounded batch at a time; scattering them into cells stays serial.
    let gather = |&base_face: &u32| {
        if base_face == NONE {
            [NONE, NONE]
        } else {
            base.at(base_face as usize)
        }
    };
    let pooled = parallel(face_map.len());
    let mut endpoints = Vec::with_capacity(CHUNK.min(face_map.len()));
    for (batch, base_faces) in face_map.chunks(CHUNK).enumerate() {
        if pooled {
            base_faces
                .par_iter()
                .map(gather)
                .collect_into_vec(&mut endpoints);
        } else {
            endpoints.clear();
            endpoints.extend(base_faces.iter().map(gather));
        }
        for (offset, (&base_face, &ends)) in base_faces.iter().zip(&endpoints).enumerate() {
            let face = batch * CHUNK + offset;
            for cell in target.at(face).into_iter().filter(|&id| id != NONE) {
                let cell = cell as usize;
                if base_face == NONE {
                    missing_face.insert(cell);
                } else if let Some((separation, face_classes)) =
                    separation.as_mut().zip(face_classes)
                {
                    separation[cell] = separation[cell].max(face_classes[face]);
                }
                intersect(&mut candidates[cell], ends);
            }
        }
    }
    drop(endpoints);
    timing.lap("cells.gather_intersect");

    let mut cell_map = vec![NONE; target.degree.len()];
    let filtered = for_cells(&mut cell_map, |cell, slot, stats| {
        if missing_face.get(cell) {
            return;
        }
        stats.eligible += 1;
        // Face matches are injective. Containment plus equal degree therefore proves equality
        // of incident face sets, without sorting or constructing the sets themselves.
        let [a, b] = candidates[cell].map(|id| {
            if id != NONE && base.degree[id as usize] == target.degree[cell] {
                id
            } else {
                NONE
            }
        });
        match (a, b) {
            (NONE, NONE) => stats.no_match += 1,
            (id, NONE) | (NONE, id) => *slot = id,
            _ => stats.ambiguous += 1,
        }
    });
    drop(candidates);
    drop(missing_face);
    timing.lap("cells.degree_filter");

    // Reuse detection must see every claim on a baseline cell, so it stays a serial scan.
    let mut used = Bits::new(base.degree.len());
    let mut reused = Bits::new(base.degree.len());
    for &id in &cell_map {
        if id != NONE && used.insert(id as usize) {
            reused.insert(id as usize);
        }
    }
    drop(used);
    timing.lap("cells.reuse_scan");
    let classified = for_cells(&mut cell_map, |cell, id, stats| {
        if *id == NONE {
            return;
        }
        if reused.get(*id as usize) {
            stats.reused_candidates += 1;
            *id = NONE;
        } else {
            stats.matched += 1;
            stats.same_index += usize::from(*id as usize == cell);
            if let Some(separation) = &separation {
                stats.separation[separation[cell] as usize] += 1;
            }
        }
    });
    timing.lap("cells.classify");
    (cell_map, filtered.merged(classified))
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct AdjacencyStats {
    pub internal_both_matched: usize,
    pub internal_same_unordered_pair: usize,
    pub boundary_owner_matched: usize,
    pub boundary_same_owner: usize,
}

pub fn adjacency(
    base: &Incidence,
    target: &Incidence,
    face_map: &[u32],
    cell_map: &[u32],
) -> AdjacencyStats {
    let mut stats = AdjacencyStats::default();
    for (face, &base_face) in face_map.iter().enumerate() {
        let [own, nei] = target.at(face);
        let owner = cell_map[own as usize];
        if owner == NONE {
            continue;
        }
        if nei == NONE {
            stats.boundary_owner_matched += 1;
            if base_face != NONE && base.at(base_face as usize) == [owner, NONE] {
                stats.boundary_same_owner += 1;
            }
        } else {
            let neighbour = cell_map[nei as usize];
            if neighbour == NONE {
                continue;
            }
            stats.internal_both_matched += 1;
            if base_face != NONE {
                let old = base.at(base_face as usize);
                if old == [owner, neighbour] || old == [neighbour, owner] {
                    stats.internal_same_unordered_pair += 1;
                }
            }
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::polymesh::face_match::tests::{mesh, pool};

    #[test]
    fn reuse_is_detected_across_tasks_and_results_do_not_depend_on_workers() {
        let tmp = tempfile::tempdir().unwrap();
        // Baseline cell k owns boundary face k; cell 39 also owns face 40, so it has degree 2.
        let owners: Vec<u32> = (0..40).chain([39]).collect();
        let base = mesh(
            &tmp.path().join("base"),
            &vec![vec![0, 1, 2]; 41],
            3,
            &owners,
            &[],
        );
        // Internal target face f < 10 is the only face of cells f and 49 - f, which lie in
        // distant chunks, so both claims on one baseline cell come from different tasks.
        // Boundary face f >= 10 is the only face of cell f.
        let owners: Vec<u32> = (0..40).collect();
        let neighbours: Vec<u32> = (0..10).map(|face| 49 - face).collect();
        let target = mesh(
            &tmp.path().join("target"),
            &vec![vec![0, 1, 2]; 40],
            3,
            &owners,
            &neighbours,
        );
        let face_map: Vec<u32> = (0..40)
            .map(|face| if face % 7 == 3 { NONE } else { face * 3 % 41 })
            .collect();
        let classes: Vec<u8> = (0..40).map(|face| (face % 6) as u8).collect();
        // Baseline faces 39 and 40 belong to the degree-2 cell, so they never match.
        let mut expected = vec![NONE; 50];
        for (face, &id) in face_map.iter().enumerate().skip(10) {
            if id < 39 {
                expected[face] = id;
            }
        }
        let [one, three] = [1, 3].map(|threads| {
            pool(threads)
                .install(|| match_cells(&base.incidence, &target.incidence, &face_map, &classes))
        });
        assert_eq!(one.0, expected);
        let stats = &one.1;
        assert_eq!(
            (
                stats.eligible,
                stats.no_match,
                stats.ambiguous,
                stats.reused_candidates,
                stats.matched
            ),
            (43, 2, 0, 18, 23)
        );
        assert_eq!(one, three);
    }
}
