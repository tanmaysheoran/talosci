//! Deterministic assembly of two disjoint conforming interior cavity replacements and exterior direct edits.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::error::{Result, TalosError};
use crate::polymesh::compose::interface::LocalCavitySpec;
use crate::polymesh::view::writer::{
    format_neighbour_labels, write_boundary_fresh, write_faces_fresh, write_labels_fresh,
    write_points_fresh, MeshHeaderCounts,
};
use crate::polymesh::view::SemanticMeshView;

/// Summary of an assembled local topology composition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologyCompositionSummary {
    pub point_count: usize,
    pub face_count: usize,
    pub internal_face_count: usize,
    pub cell_count: usize,
    pub ours_inserted_cells: usize,
    pub theirs_inserted_cells: usize,
    pub exterior_direct_moves: usize,
}

/// Compose two disjoint interior cavity replacements (and optional mapped exterior moves) into `dest_dir`.
#[allow(clippy::too_many_arguments)]
pub fn compose_local_cavities(
    base: &SemanticMeshView,
    ours: &SemanticMeshView,
    theirs: &SemanticMeshView,
    cav_o: &LocalCavitySpec,
    cav_t: &LocalCavitySpec,
    exterior_point_overrides: &BTreeMap<u32, [u8; 24]>,
    dest_dir: &Path,
) -> Result<TopologyCompositionSummary> {
    if !cav_o
        .removed_base_cells
        .is_disjoint(&cav_t.removed_base_cells)
    {
        return Err(TalosError::MergeConflict(
            "interface_mismatch: cavity replacements remove overlapping base cells".into(),
        ));
    }
    if !cav_o.ring_base_cells.is_disjoint(&cav_t.removed_base_cells)
        || !cav_t.ring_base_cells.is_disjoint(&cav_o.removed_base_cells)
        || !cav_o.seam_base_faces.is_disjoint(&cav_t.seam_base_faces)
    {
        return Err(TalosError::MergeConflict(
            "interface_mismatch: cavity support rings or cut seams overlap".into(),
        ));
    }

    let forbidden_pts: BTreeSet<u32> = cav_o
        .removed_only_base_points
        .iter()
        .chain(&cav_t.removed_only_base_points)
        .chain(&cav_o.seam_base_points)
        .chain(&cav_t.seam_base_points)
        .copied()
        .collect();
    for &p in exterior_point_overrides.keys() {
        if forbidden_pts.contains(&p) {
            return Err(TalosError::MergeConflict(format!(
                "interface_mismatch: direct edit on point {p} collides with local cavity or seam"
            )));
        }
    }

    let mut out_points: Vec<[u8; 24]> = Vec::new();
    let mut base_pt_to_out: BTreeMap<u32, u32> = BTreeMap::new();
    for bp in 0..base.points.count() as u32 {
        if cav_o.removed_only_base_points.contains(&bp)
            || cav_t.removed_only_base_points.contains(&bp)
        {
            continue;
        }
        let raw = exterior_point_overrides
            .get(&bp)
            .copied()
            .unwrap_or_else(|| base.points.raw_triple(bp as usize));
        let idx = out_points.len() as u32;
        out_points.push(raw);
        base_pt_to_out.insert(bp, idx);
    }

    let mut map_side_points =
        |side: &SemanticMeshView, cav: &LocalCavitySpec| -> BTreeMap<u32, u32> {
            let side_adj = side.incidence.build_cell_faces();
            let mut needed = BTreeSet::new();
            for &sc in &cav.inserted_side_cells {
                for &sf in side_adj.cell_faces(sc as usize) {
                    for v in side.faces.face_vertices(sf as usize) {
                        needed.insert(v);
                    }
                }
            }
            let mut map = BTreeMap::new();
            for sp in needed {
                if let Some(&bp) = cav.intact_side_to_base_point.get(&sp) {
                    if let Some(&out_p) = base_pt_to_out.get(&bp) {
                        map.insert(sp, out_p);
                        continue;
                    }
                }
                let idx = out_points.len() as u32;
                out_points.push(side.points.raw_triple(sp as usize));
                map.insert(sp, idx);
            }
            map
        };

    let ours_pt_to_out = map_side_points(ours, cav_o);
    let theirs_pt_to_out = map_side_points(theirs, cav_t);

    let mut base_cell_to_out: BTreeMap<u32, u32> = BTreeMap::new();
    let mut next_cell = 0u32;
    for bc in 0..base.incidence.cell_count() as u32 {
        if cav_o.removed_base_cells.contains(&bc) || cav_t.removed_base_cells.contains(&bc) {
            continue;
        }
        base_cell_to_out.insert(bc, next_cell);
        next_cell += 1;
    }

    let mut ours_cell_to_out: BTreeMap<u32, u32> = BTreeMap::new();
    for &sc in &cav_o.inserted_side_cells {
        ours_cell_to_out.insert(sc, next_cell);
        next_cell += 1;
    }
    let mut theirs_cell_to_out: BTreeMap<u32, u32> = BTreeMap::new();
    for &sc in &cav_t.inserted_side_cells {
        theirs_cell_to_out.insert(sc, next_cell);
        next_cell += 1;
    }
    let total_cells = next_cell as usize;

    let mut internal_faces: Vec<(u32, u32, Vec<u32>)> = Vec::new();
    let mut push_internal = |mut own: u32, mut nei: u32, mut verts: Vec<u32>| {
        if own > nei {
            std::mem::swap(&mut own, &mut nei);
            verts.reverse();
        }
        internal_faces.push((own, nei, verts));
    };

    for bf in 0..base.incidence.internal_faces() {
        let bf_u32 = bf as u32;
        let own = base.incidence.owner(bf);
        let nei = base.incidence.neighbour(bf).unwrap();
        let own_kept = base_cell_to_out.contains_key(&own);
        let nei_kept = base_cell_to_out.contains_key(&nei);
        if own_kept && nei_kept {
            let verts: Vec<u32> = base
                .faces
                .face_vertices(bf)
                .into_iter()
                .map(|v| base_pt_to_out[&v])
                .collect();
            push_internal(base_cell_to_out[&own], base_cell_to_out[&nei], verts);
        } else if own_kept != nei_kept {
            let (side, cav, side_cell_map) = if cav_o.seam_base_faces.contains(&bf_u32) {
                (ours, cav_o, &ours_cell_to_out)
            } else {
                (theirs, cav_t, &theirs_cell_to_out)
            };
            let (sf, _) = cav.seam_base_to_side_face[&bf_u32];
            let intact_bc = if own_kept { own } else { nei };
            let intact_sc = cav.intact_base_to_side_cell[&intact_bc];
            let s_own = side.incidence.owner(sf as usize);
            let s_nei = side.incidence.neighbour(sf as usize).unwrap();
            let inserted_sc = if s_own == intact_sc { s_nei } else { s_own };
            let out_intact = base_cell_to_out[&intact_bc];
            let out_inserted = side_cell_map[&inserted_sc];
            let verts: Vec<u32> = base
                .faces
                .face_vertices(bf)
                .into_iter()
                .map(|v| base_pt_to_out[&v])
                .collect();
            if own_kept {
                push_internal(out_intact, out_inserted, verts);
            } else {
                push_internal(out_inserted, out_intact, verts);
            }
        }
    }

    for (side, cav, pt_map, cell_map) in [
        (ours, cav_o, &ours_pt_to_out, &ours_cell_to_out),
        (theirs, cav_t, &theirs_pt_to_out, &theirs_cell_to_out),
    ] {
        for sf in 0..side.incidence.internal_faces() {
            let s_own = side.incidence.owner(sf);
            let s_nei = side.incidence.neighbour(sf).unwrap();
            if cav.inserted_side_cells.contains(&s_own) && cav.inserted_side_cells.contains(&s_nei)
            {
                let verts: Vec<u32> = side
                    .faces
                    .face_vertices(sf)
                    .into_iter()
                    .map(|v| pt_map[&v])
                    .collect();
                push_internal(cell_map[&s_own], cell_map[&s_nei], verts);
            }
        }
    }

    internal_faces.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let n_internal = internal_faces.len();

    let mut offsets = Vec::new();
    let mut labels = Vec::new();
    let mut owners = Vec::new();
    let mut internal_neighbours = Vec::with_capacity(n_internal);
    offsets.push(0u32);

    for (own, nei, verts) in internal_faces {
        labels.extend(verts);
        offsets.push(labels.len() as u32);
        owners.push(own);
        internal_neighbours.push(nei);
    }

    let mut out_patches = Vec::with_capacity(base.boundary.patches.len());
    for patch in &base.boundary.patches {
        let start_face = owners.len();
        for bf in patch.start_face..patch.start_face + patch.n_faces {
            let own = base.incidence.owner(bf);
            let verts: Vec<u32> = base
                .faces
                .face_vertices(bf)
                .into_iter()
                .map(|v| base_pt_to_out[&v])
                .collect();
            labels.extend(verts);
            offsets.push(labels.len() as u32);
            owners.push(base_cell_to_out[&own]);
        }
        let extras: Vec<(String, String)> = patch
            .extra_keys
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        out_patches.push((
            patch.name.clone(),
            patch.patch_type.clone(),
            start_face,
            patch.n_faces,
            extras,
        ));
    }

    let total_faces = owners.len();
    let location = base
        .points
        .header
        .location
        .as_deref()
        .unwrap_or("constant/polyMesh");
    fs::create_dir_all(dest_dir)?;
    write_points_fresh(location, &out_points, &dest_dir.join("points"))?;
    write_faces_fresh(location, &offsets, &labels, &dest_dir.join("faces"))?;
    let counts = MeshHeaderCounts {
        n_points: out_points.len(),
        n_cells: total_cells,
        n_faces: total_faces,
        n_internal,
    };
    write_labels_fresh(location, "owner", counts, &owners, &dest_dir.join("owner"))?;
    let nei_labels =
        format_neighbour_labels(&internal_neighbours, total_faces, base.incidence.padding);
    write_labels_fresh(
        location,
        "neighbour",
        counts,
        &nei_labels,
        &dest_dir.join("neighbour"),
    )?;
    write_boundary_fresh(location, &out_patches, &dest_dir.join("boundary"))?;

    let reopened = SemanticMeshView::open(dest_dir).map_err(|err| {
        TalosError::InvalidOperation(format!(
            "composed local topology failed independent reader verification: {err}"
        ))
    })?;
    if reopened.incidence.cell_count() != total_cells || reopened.faces.face_count() != total_faces
    {
        return Err(TalosError::InvalidOperation(
            "composed local topology counts disagree after re-read".into(),
        ));
    }

    Ok(TopologyCompositionSummary {
        point_count: out_points.len(),
        face_count: total_faces,
        internal_face_count: n_internal,
        cell_count: total_cells,
        ours_inserted_cells: cav_o.inserted_side_cells.len(),
        theirs_inserted_cells: cav_t.inserted_side_cells.len(),
        exterior_direct_moves: exterior_point_overrides.len(),
    })
}
