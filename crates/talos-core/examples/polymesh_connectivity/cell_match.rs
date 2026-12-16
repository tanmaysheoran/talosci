use super::foam::{Bits, Incidence, NONE};
use super::precision::Histogram;

const UNSET: u32 = u32::MAX - 1;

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

#[allow(dead_code)] // Used by the delta example.
pub fn match_cell_ids(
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
    let mut candidates = vec![[UNSET, UNSET]; target.degree.len()];
    let mut missing_face = Bits::new(target.degree.len());
    let mut separation = face_classes.map(|_| vec![0_u8; target.degree.len()]);
    for (face, &base_face) in face_map.iter().enumerate() {
        let endpoints = if base_face == NONE {
            [NONE, NONE]
        } else {
            base.at(base_face as usize)
        };
        for cell in target.at(face).into_iter().filter(|&id| id != NONE) {
            let cell = cell as usize;
            if base_face == NONE {
                missing_face.insert(cell);
            } else if let Some((separation, face_classes)) = separation.as_mut().zip(face_classes) {
                separation[cell] = separation[cell].max(face_classes[face]);
            }
            intersect(&mut candidates[cell], endpoints);
        }
    }

    let mut used = Bits::new(base.degree.len());
    let mut reused = Bits::new(base.degree.len());
    let mut stats = CellStats::default();
    let mut cell_map = vec![NONE; target.degree.len()];
    for (cell, pair) in candidates.into_iter().enumerate() {
        if missing_face.get(cell) {
            continue;
        }
        stats.eligible += 1;
        // Face matches are injective. Containment plus equal degree therefore proves equality
        // of incident face sets, without sorting or constructing the sets themselves.
        let [a, b] = pair.map(|id| {
            if id != NONE && base.degree[id as usize] == target.degree[cell] {
                id
            } else {
                NONE
            }
        });
        let id = match (a, b) {
            (NONE, NONE) => {
                stats.no_match += 1;
                continue;
            }
            (id, NONE) | (NONE, id) => id,
            _ => {
                stats.ambiguous += 1;
                continue;
            }
        };
        if used.insert(id as usize) {
            reused.insert(id as usize);
        }
        cell_map[cell] = id;
    }
    for (cell, id) in cell_map.iter_mut().enumerate() {
        if *id == NONE {
            continue;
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
    }
    (cell_map, stats)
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
