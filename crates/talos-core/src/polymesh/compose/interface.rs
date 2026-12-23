//! Exterior equivalence and closed conforming seam interface proofs for local interior cavity replacements.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::polymesh::view::SemanticMeshView;

/// Verified local interior cavity replacement with conforming exterior cut seam.
#[derive(Debug, Clone)]
pub struct LocalCavitySpec {
    pub removed_base_cells: BTreeSet<u32>,
    pub inserted_side_cells: BTreeSet<u32>,
    pub ring_base_cells: BTreeSet<u32>,
    pub seam_base_faces: BTreeSet<u32>,
    pub seam_base_to_side_face: BTreeMap<u32, (u32, bool)>,
    pub intact_base_to_side_point: BTreeMap<u32, u32>,
    pub intact_side_to_base_point: BTreeMap<u32, u32>,
    pub intact_base_to_side_cell: BTreeMap<u32, u32>,
    pub intact_side_to_base_cell: BTreeMap<u32, u32>,
    pub seam_base_points: BTreeSet<u32>,
    pub removed_only_base_points: BTreeSet<u32>,
}

fn canonical_cycle(verts: &[u32]) -> (Vec<u32>, bool) {
    let n = verts.len();
    let mut best_fwd: Option<Vec<u32>> = None;
    for shift in 0..n {
        let rot: Vec<u32> = (0..n).map(|k| verts[(shift + k) % n]).collect();
        if best_fwd.as_ref().is_none_or(|b| rot < *b) {
            best_fwd = Some(rot);
        }
    }
    let mut rev = verts.to_vec();
    rev.reverse();
    let mut best_rev: Option<Vec<u32>> = None;
    for shift in 0..n {
        let rot: Vec<u32> = (0..n).map(|k| rev[(shift + k) % n]).collect();
        if best_rev.as_ref().is_none_or(|b| rot < *b) {
            best_rev = Some(rot);
        }
    }
    let fwd = best_fwd.unwrap();
    let r = best_rev.unwrap();
    if fwd <= r {
        (fwd, false)
    } else {
        (r, true)
    }
}

/// Extract and certify a single-region interior cavity replacement with a conforming cut seam.
pub fn extract_local_cavity(
    base: &SemanticMeshView,
    side: &SemanticMeshView,
) -> Result<LocalCavitySpec, String> {
    if base.boundary.has_coupled_or_unknown_patches()
        || side.boundary.has_coupled_or_unknown_patches()
    {
        return Err(
            "coupled or unsupported boundary patches block local topology composition".into(),
        );
    }
    if base.boundary.patches.len() != side.boundary.patches.len()
        || base
            .boundary
            .patches
            .iter()
            .zip(&side.boundary.patches)
            .any(|(a, b)| {
                a.name != b.name || a.patch_type != b.patch_type || a.n_faces != b.n_faces
            })
    {
        return Err(
            "boundary patch definitions changed; exterior boundary must remain invariant".into(),
        );
    }

    let mut base_coord_map: HashMap<[u8; 24], Vec<u32>> = HashMap::new();
    let mut side_coord_map: HashMap<[u8; 24], Vec<u32>> = HashMap::new();
    for i in 0..base.points.count() {
        base_coord_map
            .entry(base.points.raw_triple(i))
            .or_default()
            .push(i as u32);
    }
    for i in 0..side.points.count() {
        side_coord_map
            .entry(side.points.raw_triple(i))
            .or_default()
            .push(i as u32);
    }

    let mut b2s_pt = BTreeMap::new();
    let mut s2b_pt = BTreeMap::new();
    for (coord, b_ids) in &base_coord_map {
        if b_ids.len() == 1 {
            if let Some(s_ids) = side_coord_map.get(coord) {
                if s_ids.len() == 1 {
                    b2s_pt.insert(b_ids[0], s_ids[0]);
                    s2b_pt.insert(s_ids[0], b_ids[0]);
                }
            }
        }
    }

    let mut side_face_lookup: HashMap<Vec<u32>, Vec<(u32, bool)>> = HashMap::new();
    for sf in 0..side.faces.face_count() {
        let verts = side.faces.face_vertices(sf);
        if verts.iter().all(|v| s2b_pt.contains_key(v)) {
            let mapped: Vec<u32> = verts.iter().map(|v| s2b_pt[v]).collect();
            let (cycle, rev) = canonical_cycle(&mapped);
            side_face_lookup
                .entry(cycle)
                .or_default()
                .push((sf as u32, rev));
        }
    }

    let mut matched_b2s_face: BTreeMap<u32, (u32, bool)> = BTreeMap::new();
    for bf in 0..base.faces.face_count() {
        let verts = base.faces.face_vertices(bf);
        if !verts.iter().all(|v| b2s_pt.contains_key(v)) {
            continue;
        }
        let (cycle, base_rev) = canonical_cycle(&verts);
        let Some(cands) = side_face_lookup.get(&cycle) else {
            continue;
        };
        if cands.len() != 1 {
            return Err(format!("ambiguous duplicate face cycle at base face {bf}"));
        }
        let (sf, side_rev) = cands[0];
        let flipped = base_rev != side_rev;
        let bp = base.boundary.patch_for_face(bf);
        let sp = side.boundary.patch_for_face(sf as usize);
        match (bp, sp) {
            (None, None) => {}
            (Some(a), Some(b)) if a.name == b.name && !flipped => {}
            _ => continue,
        }
        matched_b2s_face.insert(bf as u32, (sf, flipped));
    }

    let base_adj = base.incidence.build_cell_faces();
    let side_adj = side.incidence.build_cell_faces();
    let mut intact_b2s_cell = BTreeMap::new();
    let mut intact_s2b_cell = BTreeMap::new();

    for bc in 0..base.incidence.cell_count() {
        let b_faces = base_adj.cell_faces(bc);
        if !b_faces.iter().all(|bf| matched_b2s_face.contains_key(bf)) {
            continue;
        }
        let mut candidate_side_cells: Option<BTreeSet<u32>> = None;
        for &bf in b_faces {
            let (sf, _) = matched_b2s_face[&bf];
            let mut endpoints = BTreeSet::new();
            endpoints.insert(side.incidence.owner(sf as usize));
            if let Some(nei) = side.incidence.neighbour(sf as usize) {
                endpoints.insert(nei);
            }
            candidate_side_cells = Some(match candidate_side_cells {
                None => endpoints,
                Some(prev) => prev.intersection(&endpoints).copied().collect(),
            });
        }
        let Some(cands) = candidate_side_cells else {
            continue;
        };
        if cands.len() != 1 {
            continue;
        }
        let sc = *cands.iter().next().unwrap();
        let s_faces = side_adj.cell_faces(sc as usize);
        if s_faces.len() != b_faces.len() {
            continue;
        }
        let mapped_set: BTreeSet<u32> = b_faces.iter().map(|bf| matched_b2s_face[bf].0).collect();
        let actual_set: BTreeSet<u32> = s_faces.iter().copied().collect();
        if mapped_set != actual_set {
            continue;
        }
        if intact_s2b_cell.contains_key(&sc) {
            return Err("non-injective intact cell mapping".into());
        }
        intact_b2s_cell.insert(bc as u32, sc);
        intact_s2b_cell.insert(sc, bc as u32);
    }

    let removed_base_cells: BTreeSet<u32> = (0..base.incidence.cell_count() as u32)
        .filter(|c| !intact_b2s_cell.contains_key(c))
        .collect();
    let inserted_side_cells: BTreeSet<u32> = (0..side.incidence.cell_count() as u32)
        .filter(|c| !intact_s2b_cell.contains_key(c))
        .collect();

    if removed_base_cells.is_empty() && inserted_side_cells.is_empty() {
        return Err("no interior topology replacement detected".into());
    }
    if removed_base_cells.is_empty() || inserted_side_cells.is_empty() {
        return Err("asymmetric topology change without balanced cavity replacement".into());
    }

    for bf in base.incidence.internal_faces()..base.faces.face_count() {
        let own = base.incidence.owner(bf);
        if removed_base_cells.contains(&own) {
            return Err(format!(
                "boundary face {bf} touches replaced cell {own}; exterior boundary must stay intact"
            ));
        }
    }

    let mut seam_base_faces = BTreeSet::new();
    let mut seam_base_to_side_face = BTreeMap::new();
    let mut seam_base_points = BTreeSet::new();
    let mut seam_side_faces_seen = BTreeSet::new();

    for bf in 0..base.incidence.internal_faces() {
        let own = base.incidence.owner(bf);
        let nei = base.incidence.neighbour(bf).unwrap();
        let own_rm = removed_base_cells.contains(&own);
        let nei_rm = removed_base_cells.contains(&nei);
        if own_rm == nei_rm {
            continue;
        }
        let bf_u32 = bf as u32;
        let Some(&(sf, flipped)) = matched_b2s_face.get(&bf_u32) else {
            return Err(format!(
                "seam face {bf} is missing or modified in side mesh"
            ));
        };
        let intact_bc = if own_rm { nei } else { own };
        let expected_sc = intact_b2s_cell[&intact_bc];
        let s_own = side.incidence.owner(sf as usize);
        let s_nei = side
            .incidence
            .neighbour(sf as usize)
            .ok_or_else(|| format!("seam face {bf} became a boundary face in side mesh"))?;
        let side_other = if s_own == expected_sc {
            s_nei
        } else if s_nei == expected_sc {
            s_own
        } else {
            return Err(format!(
                "seam face {bf} does not touch mapped intact cell {expected_sc}"
            ));
        };
        if !inserted_side_cells.contains(&side_other) {
            return Err(format!(
                "seam face {bf} does not connect to inserted cavity in side mesh"
            ));
        }
        let base_out_from_intact = own == intact_bc;
        let side_out_from_intact = s_own == expected_sc;
        if (base_out_from_intact == side_out_from_intact) == flipped {
            return Err(format!(
                "seam face {bf} has inconsistent orientation across cut"
            ));
        }
        seam_base_faces.insert(bf_u32);
        seam_base_to_side_face.insert(bf_u32, (sf, flipped));
        seam_side_faces_seen.insert(sf);
        for v in base.faces.face_vertices(bf) {
            seam_base_points.insert(v);
        }
    }

    for sf in 0..side.incidence.internal_faces() {
        let own = side.incidence.owner(sf);
        let nei = side.incidence.neighbour(sf).unwrap();
        let own_ins = inserted_side_cells.contains(&own);
        let nei_ins = inserted_side_cells.contains(&nei);
        if own_ins != nei_ins && !seam_side_faces_seen.contains(&(sf as u32)) {
            return Err(format!(
                "side cut face {sf} has no corresponding base seam face (unconforming interface)"
            ));
        }
    }

    let mut intact_base_points = BTreeSet::new();
    for &bc in intact_b2s_cell.keys() {
        for &bf in base_adj.cell_faces(bc as usize) {
            for v in base.faces.face_vertices(bf as usize) {
                intact_base_points.insert(v);
            }
        }
    }
    let mut ring_base_cells = BTreeSet::new();
    for &bc in intact_b2s_cell.keys() {
        let touches_seam = base_adj.cell_faces(bc as usize).iter().any(|&bf| {
            base.faces
                .face_vertices(bf as usize)
                .iter()
                .any(|v| seam_base_points.contains(v))
        });
        if touches_seam {
            ring_base_cells.insert(bc);
        }
    }

    let removed_only_base_points: BTreeSet<u32> = (0..base.points.count() as u32)
        .filter(|p| !intact_base_points.contains(p))
        .collect();

    Ok(LocalCavitySpec {
        removed_base_cells,
        inserted_side_cells,
        ring_base_cells,
        seam_base_faces,
        seam_base_to_side_face,
        intact_base_to_side_point: b2s_pt,
        intact_side_to_base_point: s2b_pt,
        intact_base_to_side_cell: intact_b2s_cell,
        intact_side_to_base_cell: intact_s2b_cell,
        seam_base_points,
        removed_only_base_points,
    })
}
