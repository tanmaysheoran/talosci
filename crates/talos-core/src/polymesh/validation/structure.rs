//! Structural manifold closure, directed-edge pairing, and face-shell connectivity checks.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::polymesh::validation::{CheckRecord, CheckStatus, ValidationWitness};
use crate::polymesh::view::SemanticMeshView;

/// Verify finite coordinates, boundary patch support, and closed single-shell cell manifolds.
pub(crate) fn check_structure(view: &SemanticMeshView) -> (CheckRecord, Vec<ValidationWitness>) {
    let mut witnesses = Vec::new();
    let mut bad_entities = Vec::new();

    for i in 0..view.points.count() {
        if !view.points.point(i).iter().all(|v| v.is_finite()) {
            bad_entities.push(i as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "structure".into(),
                    reason_code: "unsupported_format".into(),
                    entity_kind: "point".into(),
                    entity_ids: vec![i as u32],
                    actual: f64::NAN,
                    expected: "finite IEEE-754 scalar".into(),
                    message: format!("point {i} contains non-finite coordinate"),
                });
            }
        }
    }
    if !bad_entities.is_empty() {
        return (
            CheckRecord {
                name: "structure".into(),
                version: 1,
                status: CheckStatus::Fail,
                reason_code: Some("unsupported_format".into()),
                message: format!(
                    "{} non-finite point coordinates detected",
                    bad_entities.len()
                ),
                entity_ids: bad_entities.into_iter().take(32).collect(),
                metrics: serde_json::json!({}),
            },
            witnesses,
        );
    }

    if view.boundary.has_coupled_or_unknown_patches() {
        return (
            CheckRecord {
                name: "structure".into(),
                version: 1,
                status: CheckStatus::Inconclusive,
                reason_code: Some("unsupported_format".into()),
                message: "mesh contains coupled or unsupported boundary patch types".into(),
                entity_ids: Vec::new(),
                metrics: serde_json::json!({}),
            },
            witnesses,
        );
    }

    let adj = view.incidence.build_cell_faces();
    let mut failed_cells = Vec::new();

    for cell in 0..view.incidence.cell_count() {
        let cell_faces = adj.cell_faces(cell);
        if cell_faces.len() < 4 {
            failed_cells.push(cell as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "structure".into(),
                    reason_code: "inverted_cell".into(),
                    entity_kind: "cell".into(),
                    entity_ids: vec![cell as u32],
                    actual: cell_faces.len() as f64,
                    expected: ">= 4 faces".into(),
                    message: format!("cell {cell} has only {} faces", cell_faces.len()),
                });
            }
            continue;
        }

        let mut unique_faces = BTreeSet::new();
        let mut directed_edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut edge_to_faces: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        let mut duplicate_face = false;

        for (local_idx, &face_u32) in cell_faces.iter().enumerate() {
            if !unique_faces.insert(face_u32) {
                duplicate_face = true;
                break;
            }
            let f = face_u32 as usize;
            let mut verts = view.faces.face_vertices(f);
            if view.incidence.owner(f) != cell as u32 {
                verts.reverse();
            }
            let n = verts.len();
            for k in 0..n {
                let u = verts[k];
                let v = verts[(k + 1) % n];
                *directed_edges.entry((u, v)).or_insert(0) += 1;
                let canon = if u < v { (u, v) } else { (v, u) };
                edge_to_faces.entry(canon).or_default().push(local_idx);
            }
        }

        if duplicate_face {
            failed_cells.push(cell as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "structure".into(),
                    reason_code: "interface_mismatch".into(),
                    entity_kind: "cell".into(),
                    entity_ids: vec![cell as u32],
                    actual: 1.0,
                    expected: "unique face incidence per cell".into(),
                    message: format!("cell {cell} references a face multiple times"),
                });
            }
            continue;
        }

        let mut manifold_ok = true;
        for (&(u, v), &count) in &directed_edges {
            if count != 1 || directed_edges.get(&(v, u)).copied().unwrap_or(0) != 1 {
                manifold_ok = false;
                break;
            }
        }
        if !manifold_ok {
            failed_cells.push(cell as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "structure".into(),
                    reason_code: "interface_mismatch".into(),
                    entity_kind: "cell".into(),
                    entity_ids: vec![cell as u32],
                    actual: 0.0,
                    expected: "closed oriented manifold shell".into(),
                    message: format!("cell {cell} has unpaired or non-manifold directed edges"),
                });
            }
            continue;
        }

        let mut visited = vec![false; cell_faces.len()];
        let mut queue = VecDeque::new();
        visited[0] = true;
        queue.push_back(0usize);
        let mut reached = 1usize;
        let mut face_neighbors: Vec<Vec<usize>> = vec![Vec::new(); cell_faces.len()];
        for list in edge_to_faces.values() {
            if list.len() == 2 {
                face_neighbors[list[0]].push(list[1]);
                face_neighbors[list[1]].push(list[0]);
            }
        }
        while let Some(cur) = queue.pop_front() {
            for &nxt in &face_neighbors[cur] {
                if !visited[nxt] {
                    visited[nxt] = true;
                    reached += 1;
                    queue.push_back(nxt);
                }
            }
        }
        if reached != cell_faces.len() {
            failed_cells.push(cell as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "structure".into(),
                    reason_code: "interface_mismatch".into(),
                    entity_kind: "cell".into(),
                    entity_ids: vec![cell as u32],
                    actual: reached as f64,
                    expected: format!("single connected shell of {} faces", cell_faces.len()),
                    message: format!("cell {cell} has disconnected face shells"),
                });
            }
        }
    }

    if !failed_cells.is_empty() {
        return (
            CheckRecord {
                name: "structure".into(),
                version: 1,
                status: CheckStatus::Fail,
                reason_code: Some("interface_mismatch".into()),
                message: format!("{} cells failed closed manifold checks", failed_cells.len()),
                entity_ids: failed_cells.into_iter().take(32).collect(),
                metrics: serde_json::json!({
                    "cells_checked": view.incidence.cell_count(),
                    "faces_checked": view.faces.face_count(),
                }),
            },
            witnesses,
        );
    }

    (
        CheckRecord {
            name: "structure".into(),
            version: 1,
            status: CheckStatus::Pass,
            reason_code: None,
            message: format!(
                "verified closed oriented manifold across {} cells and {} faces",
                view.incidence.cell_count(),
                view.faces.face_count()
            ),
            entity_ids: Vec::new(),
            metrics: serde_json::json!({
                "cells_checked": view.incidence.cell_count(),
                "faces_checked": view.faces.face_count(),
            }),
        },
        witnesses,
    )
}
