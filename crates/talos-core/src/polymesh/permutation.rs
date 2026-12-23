//! Verified bijection proofs for renumbered OpenFOAM meshes with cycle and incidence checks.

use std::collections::{BTreeMap, HashMap};

use crate::polymesh::correspondence::{IdentityProofKind, SideCorrespondence};
use crate::polymesh::view::SemanticMeshView;

const UNMAPPED: u32 = u32::MAX;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CanonicalCycle {
    vertices: Vec<u32>,
}

fn canonicalize_polygon(verts: &[u32]) -> (CanonicalCycle, bool) {
    let n = verts.len();
    let mut best_fwd: Option<Vec<u32>> = None;
    for shift in 0..n {
        let mut rot = Vec::with_capacity(n);
        for k in 0..n {
            rot.push(verts[(shift + k) % n]);
        }
        if best_fwd.as_ref().is_none_or(|b| rot < *b) {
            best_fwd = Some(rot);
        }
    }
    let mut rev_verts = verts.to_vec();
    rev_verts.reverse();
    let mut best_rev: Option<Vec<u32>> = None;
    for shift in 0..n {
        let mut rot = Vec::with_capacity(n);
        for k in 0..n {
            rot.push(rev_verts[(shift + k) % n]);
        }
        if best_rev.as_ref().is_none_or(|b| rot < *b) {
            best_rev = Some(rot);
        }
    }
    let fwd = best_fwd.unwrap();
    let rev = best_rev.unwrap();
    if fwd <= rev {
        (CanonicalCycle { vertices: fwd }, false)
    } else {
        (CanonicalCycle { vertices: rev }, true)
    }
}

fn vertex_degrees(view: &SemanticMeshView) -> Vec<u32> {
    let mut deg = vec![0u32; view.points.count()];
    for f in 0..view.faces.face_count() {
        for v in view.faces.face_vertices(f) {
            deg[v as usize] += 1;
        }
    }
    deg
}

fn patch_counts(view: &SemanticMeshView) -> BTreeMap<&str, (&str, usize)> {
    view.boundary
        .patches
        .iter()
        .map(|p| (p.name.as_str(), (p.patch_type.as_str(), p.n_faces)))
        .collect()
}

/// Attempt to establish a unique, verified bijection between `base` and `side` (Path B).
pub fn prove_permutation(
    base: &SemanticMeshView,
    side: &SemanticMeshView,
    explicit_base_to_side: Option<&[u32]>,
) -> SideCorrespondence {
    if base.boundary.has_coupled_or_unknown_patches()
        || side.boundary.has_coupled_or_unknown_patches()
    {
        return SideCorrespondence::unsupported(
            "unsupported_format",
            "coupled or unsupported boundary patches block permutation proof",
        );
    }
    let n_pts = base.points.count();
    let n_faces = base.faces.face_count();
    let n_cells = base.incidence.cell_count();
    if n_pts != side.points.count()
        || n_faces != side.faces.face_count()
        || n_cells != side.incidence.cell_count()
        || base.incidence.internal_faces() != side.incidence.internal_faces()
        || patch_counts(base) != patch_counts(side)
    {
        return SideCorrespondence::ambiguous(
            "topology_changed",
            "counts or boundary patch summaries disagree with a pure permutation",
        );
    }

    let (mut b2s_pt, mut s2b_pt) = if let Some(explicit) = explicit_base_to_side {
        if explicit.len() != n_pts {
            return SideCorrespondence::ambiguous(
                "ambiguous_correspondence",
                "explicit permutation length does not match point count",
            );
        }
        let mut inv = vec![UNMAPPED; n_pts];
        for (b, &s) in explicit.iter().enumerate() {
            let su = s as usize;
            if su >= n_pts || inv[su] != UNMAPPED {
                return SideCorrespondence::ambiguous(
                    "ambiguous_correspondence",
                    "explicit permutation is not a bijection",
                );
            }
            inv[su] = b as u32;
        }
        (explicit.to_vec(), inv)
    } else {
        match derive_unique_point_bijection(base, side) {
            Ok(pair) => pair,
            Err(note) => {
                return SideCorrespondence::ambiguous("ambiguous_correspondence", note);
            }
        }
    };

    if b2s_pt.contains(&UNMAPPED) || s2b_pt.contains(&UNMAPPED) {
        if let Err(note) = propagate_unique_face_anchors(base, side, &mut b2s_pt, &mut s2b_pt) {
            return SideCorrespondence::ambiguous("ambiguous_correspondence", note);
        }
    }
    if b2s_pt.contains(&UNMAPPED) || s2b_pt.contains(&UNMAPPED) {
        return SideCorrespondence::ambiguous(
            "ambiguous_correspondence",
            "unable to prove a complete one-to-one vertex bijection without ambiguity",
        );
    }

    verify_cycles_and_incidence(base, side, b2s_pt, s2b_pt)
}

fn derive_unique_point_bijection(
    base: &SemanticMeshView,
    side: &SemanticMeshView,
) -> Result<(Vec<u32>, Vec<u32>), String> {
    let n_pts = base.points.count();
    let deg_b = vertex_degrees(base);
    let deg_s = vertex_degrees(side);
    let mut base_buckets: HashMap<([u8; 24], u32), Vec<u32>> = HashMap::new();
    let mut side_buckets: HashMap<([u8; 24], u32), Vec<u32>> = HashMap::new();
    for i in 0..n_pts {
        base_buckets
            .entry((base.points.raw_triple(i), deg_b[i]))
            .or_default()
            .push(i as u32);
        side_buckets
            .entry((side.points.raw_triple(i), deg_s[i]))
            .or_default()
            .push(i as u32);
    }

    let mut b2s = vec![UNMAPPED; n_pts];
    let mut s2b = vec![UNMAPPED; n_pts];
    for (key, b_ids) in &base_buckets {
        if b_ids.len() > 1 {
            return Err("duplicate coordinates and degrees create ambiguous point symmetry".into());
        }
        if let Some(s_ids) = side_buckets.get(key) {
            if s_ids.len() > 1 {
                return Err("side mesh has duplicate coordinates matching a base landmark".into());
            }
            let b = b_ids[0] as usize;
            let s = s_ids[0] as usize;
            b2s[b] = s as u32;
            s2b[s] = b as u32;
        }
    }
    Ok((b2s, s2b))
}

fn propagate_unique_face_anchors(
    base: &SemanticMeshView,
    side: &SemanticMeshView,
    b2s: &mut [u32],
    s2b: &mut [u32],
) -> Result<(), String> {
    let mut side_faces_by_key: HashMap<(usize, Vec<u32>), Vec<u32>> = HashMap::new();
    for sf in 0..side.faces.face_count() {
        let verts = side.faces.face_vertices(sf);
        let mut mapped: Vec<u32> = verts
            .iter()
            .filter_map(|&v| (s2b[v as usize] != UNMAPPED).then_some(v))
            .collect();
        if mapped.len() + 1 == verts.len() {
            mapped.sort_unstable();
            let unmapped_v = *verts
                .iter()
                .find(|&&v| s2b[v as usize] == UNMAPPED)
                .unwrap();
            side_faces_by_key
                .entry((verts.len(), mapped))
                .or_default()
                .push(unmapped_v);
        }
    }

    let mut proposed: BTreeMap<u32, u32> = BTreeMap::new();
    for bf in 0..base.faces.face_count() {
        let verts = base.faces.face_vertices(bf);
        let mut mapped_in_side = Vec::new();
        let mut unmapped_b = None;
        let mut unmapped_count = 0usize;
        for &v in &verts {
            let mv = b2s[v as usize];
            if mv == UNMAPPED {
                unmapped_b = Some(v);
                unmapped_count += 1;
            } else {
                mapped_in_side.push(mv);
            }
        }
        if unmapped_count != 1 {
            continue;
        }
        mapped_in_side.sort_unstable();
        let Some(cands) = side_faces_by_key.get(&(verts.len(), mapped_in_side)) else {
            continue;
        };
        let mut unique_cands = cands.clone();
        unique_cands.sort_unstable();
        unique_cands.dedup();
        if unique_cands.len() != 1 {
            return Err("multiple unmapped vertices satisfy the same face anchor".into());
        }
        let b = unmapped_b.unwrap();
        let s = unique_cands[0];
        if let Some(&prev) = proposed.get(&b) {
            if prev != s {
                return Err("conflicting face-anchor deductions for moved vertex".into());
            }
        } else {
            proposed.insert(b, s);
        }
    }

    for (b, s) in proposed {
        if b2s[b as usize] != UNMAPPED || s2b[s as usize] != UNMAPPED {
            return Err("non-injective vertex anchor deduction".into());
        }
        b2s[b as usize] = s;
        s2b[s as usize] = b;
    }
    Ok(())
}

fn verify_cycles_and_incidence(
    base: &SemanticMeshView,
    side: &SemanticMeshView,
    b2s_pt: Vec<u32>,
    s2b_pt: Vec<u32>,
) -> SideCorrespondence {
    let n_faces = base.faces.face_count();
    let n_cells = base.incidence.cell_count();
    let mut side_cycle_map: HashMap<CanonicalCycle, Vec<(u32, bool)>> =
        HashMap::with_capacity(n_faces);
    for sf in 0..n_faces {
        let (cycle, rev) = canonicalize_polygon(&side.faces.face_vertices(sf));
        side_cycle_map
            .entry(cycle)
            .or_default()
            .push((sf as u32, rev));
    }

    let mut b2s_face = vec![UNMAPPED; n_faces];
    let mut s2b_face = vec![UNMAPPED; n_faces];
    let mut face_flipped = vec![false; n_faces];
    for bf in 0..n_faces {
        let mapped_verts: Vec<u32> = base
            .faces
            .face_vertices(bf)
            .into_iter()
            .map(|v| b2s_pt[v as usize])
            .collect();
        let (cycle, base_rev) = canonicalize_polygon(&mapped_verts);
        let Some(matches) = side_cycle_map.get(&cycle) else {
            return SideCorrespondence::ambiguous(
                "ambiguous_correspondence",
                format!("base face {bf} has no matching cycle in side mesh"),
            );
        };
        if matches.len() != 1 {
            return SideCorrespondence::ambiguous(
                "ambiguous_correspondence",
                format!("duplicate canonical face cycle at base face {bf}"),
            );
        }
        let (sf, side_rev) = matches[0];
        if s2b_face[sf as usize] != UNMAPPED {
            return SideCorrespondence::ambiguous(
                "ambiguous_correspondence",
                format!("non-injective face correspondence at side face {sf}"),
            );
        }
        let flipped = base_rev != side_rev;
        let base_patch = base.boundary.patch_for_face(bf);
        let side_patch = side.boundary.patch_for_face(sf as usize);
        match (base_patch, side_patch) {
            (None, None) => {}
            (Some(bp), Some(sp)) if bp.name == sp.name && bp.patch_type == sp.patch_type => {
                if flipped {
                    return SideCorrespondence::ambiguous(
                        "ambiguous_correspondence",
                        format!("boundary face {bf} reversed orientation under permutation"),
                    );
                }
            }
            _ => {
                return SideCorrespondence::ambiguous(
                    "ambiguous_correspondence",
                    format!("face {bf} changed internal/boundary patch assignment"),
                );
            }
        }
        b2s_face[bf] = sf;
        s2b_face[sf as usize] = bf as u32;
        face_flipped[bf] = flipped;
    }

    let mut b2s_cell = vec![UNMAPPED; n_cells];
    let mut s2b_cell = vec![UNMAPPED; n_cells];
    for bf in 0..n_faces {
        let sf = b2s_face[bf] as usize;
        let b_own = base.incidence.owner(bf);
        let b_nei = base.incidence.neighbour(bf);
        let s_own = side.incidence.owner(sf);
        let s_nei = side.incidence.neighbour(sf);
        let pairs: Vec<(u32, u32)> = match (b_nei, s_nei, face_flipped[bf]) {
            (None, None, false) => vec![(b_own, s_own)],
            (Some(bn), Some(sn), false) => vec![(b_own, s_own), (bn, sn)],
            (Some(bn), Some(sn), true) => vec![(b_own, sn), (bn, s_own)],
            _ => {
                return SideCorrespondence::ambiguous(
                    "ambiguous_correspondence",
                    format!("inconsistent cell incidence at face {bf}"),
                );
            }
        };
        for (bc, sc) in pairs {
            if b2s_cell[bc as usize] == UNMAPPED && s2b_cell[sc as usize] == UNMAPPED {
                b2s_cell[bc as usize] = sc;
                s2b_cell[sc as usize] = bc;
            } else if b2s_cell[bc as usize] != sc || s2b_cell[sc as usize] != bc {
                return SideCorrespondence::ambiguous(
                    "ambiguous_correspondence",
                    format!("inconsistent cell mapping at base cell {bc}"),
                );
            }
        }
    }
    if b2s_cell.contains(&UNMAPPED) || s2b_cell.contains(&UNMAPPED) {
        return SideCorrespondence::ambiguous(
            "ambiguous_correspondence",
            "incomplete cell bijection after face verification",
        );
    }

    SideCorrespondence {
        kind: IdentityProofKind::VerifiedPermutation,
        point_base_to_side: Some(b2s_pt),
        point_side_to_base: Some(s2b_pt),
        face_base_to_side: Some(b2s_face),
        cell_base_to_side: Some(b2s_cell),
        framing_only_changed: false,
        reason_codes: Vec::new(),
        notes: vec![
            "verified bijective point, face, cycle, orientation, and cell permutation".into(),
        ],
    }
}
