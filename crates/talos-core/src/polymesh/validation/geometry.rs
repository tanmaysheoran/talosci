//! Translation-invariant planar convex face certification and signed cell volume checks.

use std::collections::BTreeSet;

use crate::polymesh::validation::{CheckRecord, CheckStatus, ValidationWitness};
use crate::polymesh::view::SemanticMeshView;

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) struct FaceGeom {
    pub area_vec: [f64; 3],
    pub area: f64,
    pub centroid: [f64; 3],
    pub unit_normal: [f64; 3],
    pub origin: [f64; 3],
}

enum FaceCert {
    Valid(FaceGeom),
    Fail(String),
    Inconclusive(String),
}

fn orient_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_intersect_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let o1 = orient_2d(a, b, c);
    let o2 = orient_2d(a, b, d);
    let o3 = orient_2d(c, d, a);
    let o4 = orient_2d(c, d, b);
    (o1 * o2 < 0.0) && (o3 * o4 < 0.0)
}

fn certify_face(pts: &[[f64; 3]]) -> FaceCert {
    let n = pts.len();
    if n < 3 {
        return FaceCert::Fail("face has fewer than 3 vertices".into());
    }
    let origin = pts[0];
    let rel: Vec<[f64; 3]> = pts.iter().map(|&p| sub(p, origin)).collect();
    let diameter = rel.iter().map(|&v| norm(v)).fold(0.0_f64, f64::max);
    if !diameter.is_finite() || diameter == 0.0 {
        return FaceCert::Fail("degenerate zero-diameter face".into());
    }

    let mut best_cross = [0.0; 3];
    let mut best_norm = 0.0_f64;
    for i in 1..n - 1 {
        let c = cross(rel[i], rel[i + 1]);
        let cn = norm(c);
        if cn > best_norm {
            best_norm = cn;
            best_cross = c;
        }
    }
    if best_norm <= 1e-14 * diameter * diameter {
        return FaceCert::Fail("collinear or zero-area face".into());
    }
    let unit_normal = [
        best_cross[0] / best_norm,
        best_cross[1] / best_norm,
        best_cross[2] / best_norm,
    ];

    let plane_tol = 1e-5 * diameter + 1e-12;
    for &v in &rel {
        if dot(v, unit_normal).abs() > plane_tol {
            return FaceCert::Inconclusive(
                "warped non-planar face outside convex planar validation profile".into(),
            );
        }
    }

    let ax = unit_normal[0].abs();
    let ay = unit_normal[1].abs();
    let az = unit_normal[2].abs();
    let proj: Vec<[f64; 2]> = if ax >= ay && ax >= az {
        if unit_normal[0] >= 0.0 {
            rel.iter().map(|p| [p[1], p[2]]).collect()
        } else {
            rel.iter().map(|p| [p[2], p[1]]).collect()
        }
    } else if ay >= az {
        if unit_normal[1] >= 0.0 {
            rel.iter().map(|p| [p[2], p[0]]).collect()
        } else {
            rel.iter().map(|p| [p[0], p[2]]).collect()
        }
    } else if unit_normal[2] >= 0.0 {
        rel.iter().map(|p| [p[0], p[1]]).collect()
    } else {
        rel.iter().map(|p| [p[1], p[0]]).collect()
    };

    if n > 3 {
        for i in 0..n {
            let a = proj[i];
            let b = proj[(i + 1) % n];
            for j in (i + 2)..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                if segments_intersect_2d(a, b, proj[j], proj[(j + 1) % n]) {
                    return FaceCert::Fail("self-crossing polygon face".into());
                }
            }
        }
        let turn_tol = 1e-10 * diameter * diameter;
        let mut sign = 0.0_f64;
        for i in 0..n {
            let t = orient_2d(proj[i], proj[(i + 1) % n], proj[(i + 2) % n]);
            if t.abs() <= turn_tol {
                continue;
            }
            if sign == 0.0 {
                sign = t.signum();
            } else if t.signum() != sign {
                return FaceCert::Inconclusive(
                    "concave polygon face outside convex validation profile".into(),
                );
            }
        }
    }

    let mut area_vec = [0.0; 3];
    let mut weighted_centroid = [0.0; 3];
    let mut total_tri_area = 0.0;
    for i in 1..n - 1 {
        let tri_cross = cross(rel[i], rel[i + 1]);
        let tri_area = 0.5 * norm(tri_cross);
        area_vec[0] += 0.5 * tri_cross[0];
        area_vec[1] += 0.5 * tri_cross[1];
        area_vec[2] += 0.5 * tri_cross[2];
        let tri_c = [
            (rel[i][0] + rel[i + 1][0]) / 3.0,
            (rel[i][1] + rel[i + 1][1]) / 3.0,
            (rel[i][2] + rel[i + 1][2]) / 3.0,
        ];
        weighted_centroid[0] += tri_c[0] * tri_area;
        weighted_centroid[1] += tri_c[1] * tri_area;
        weighted_centroid[2] += tri_c[2] * tri_area;
        total_tri_area += tri_area;
    }
    let area = norm(area_vec);
    if !area.is_finite() || area <= 1e-15 * diameter * diameter {
        return FaceCert::Fail("zero-area face".into());
    }
    let unit = [area_vec[0] / area, area_vec[1] / area, area_vec[2] / area];
    let centroid = [
        origin[0] + weighted_centroid[0] / total_tri_area,
        origin[1] + weighted_centroid[1] / total_tri_area,
        origin[2] + weighted_centroid[2] / total_tri_area,
    ];
    FaceCert::Valid(FaceGeom {
        area_vec,
        area,
        centroid,
        unit_normal: unit,
        origin,
    })
}

/// Validate face geometry and convex cell signed volumes, returning per-cell volumes and face areas.
pub(crate) fn check_geometry(
    view: &SemanticMeshView,
) -> (
    CheckRecord,
    Vec<ValidationWitness>,
    Vec<f64>,
    Vec<Option<FaceGeom>>,
) {
    let n_faces = view.faces.face_count();
    let n_cells = view.incidence.cell_count();
    let mut witnesses = Vec::new();
    let mut face_geoms: Vec<Option<FaceGeom>> = Vec::with_capacity(n_faces);
    let mut failed_faces = Vec::new();
    let mut inconclusive_faces = Vec::new();

    for f in 0..n_faces {
        let verts = view.faces.face_vertices(f);
        let pts: Vec<[f64; 3]> = verts
            .iter()
            .map(|&v| view.points.point(v as usize))
            .collect();
        match certify_face(&pts) {
            FaceCert::Valid(geom) => face_geoms.push(Some(geom)),
            FaceCert::Fail(msg) => {
                face_geoms.push(None);
                failed_faces.push(f as u32);
                if witnesses.len() < 16 {
                    witnesses.push(ValidationWitness {
                        check: "geometry".into(),
                        reason_code: "inverted_cell".into(),
                        entity_kind: "face".into(),
                        entity_ids: vec![f as u32],
                        actual: 0.0,
                        expected: "positive non-degenerate face area".into(),
                        message: format!("face {f}: {msg}"),
                    });
                }
            }
            FaceCert::Inconclusive(msg) => {
                face_geoms.push(None);
                inconclusive_faces.push(f as u32);
                if witnesses.len() < 16 {
                    witnesses.push(ValidationWitness {
                        check: "geometry".into(),
                        reason_code: "validation_inconclusive".into(),
                        entity_kind: "face".into(),
                        entity_ids: vec![f as u32],
                        actual: 0.0,
                        expected: "planar simple convex face".into(),
                        message: format!("face {f}: {msg}"),
                    });
                }
            }
        }
    }

    let adj = view.incidence.build_cell_faces();
    let mut cell_volumes = vec![0.0_f64; n_cells];
    let mut inverted_cells = Vec::new();
    let mut inconclusive_cells = Vec::new();

    for (cell, vol_slot) in cell_volumes.iter_mut().enumerate().take(n_cells) {
        let faces = adj.cell_faces(cell);
        let mut unique_verts = BTreeSet::new();
        for &f in faces {
            for v in view.faces.face_vertices(f as usize) {
                unique_verts.insert(v);
            }
        }
        if unique_verts.len() < 4 {
            inverted_cells.push(cell as u32);
            continue;
        }
        let v_pts: Vec<[f64; 3]> = unique_verts
            .iter()
            .map(|&v| view.points.point(v as usize))
            .collect();
        let inv_n = 1.0 / v_pts.len() as f64;
        let q = [
            v_pts.iter().map(|p| p[0]).sum::<f64>() * inv_n,
            v_pts.iter().map(|p| p[1]).sum::<f64>() * inv_n,
            v_pts.iter().map(|p| p[2]).sum::<f64>() * inv_n,
        ];
        let cell_scale = v_pts
            .iter()
            .map(|&p| norm(sub(p, q)))
            .fold(0.0_f64, f64::max);

        let mut vol6 = 0.0_f64;
        let mut cell_has_missing_face = false;
        let mut non_convex_plane = false;
        for &face_u32 in faces {
            let f = face_u32 as usize;
            let is_owner = view.incidence.owner(f) == cell as u32;
            let mut loop_verts = view.faces.face_vertices(f);
            if !is_owner {
                loop_verts.reverse();
            }
            let a = sub(view.points.point(loop_verts[0] as usize), q);
            for k in 1..loop_verts.len() - 1 {
                let b = sub(view.points.point(loop_verts[k] as usize), q);
                let c = sub(view.points.point(loop_verts[k + 1] as usize), q);
                vol6 += dot(a, cross(b, c));
            }
            if let Some(geom) = &face_geoms[f] {
                let n_out = if is_owner {
                    geom.unit_normal
                } else {
                    [
                        -geom.unit_normal[0],
                        -geom.unit_normal[1],
                        -geom.unit_normal[2],
                    ]
                };
                let tol = 1e-5 * cell_scale + 1e-11;
                for &vp in &v_pts {
                    if dot(sub(vp, geom.origin), n_out) > tol {
                        non_convex_plane = true;
                        break;
                    }
                }
            } else {
                cell_has_missing_face = true;
            }
        }
        let vol = vol6 / 6.0;
        *vol_slot = vol;
        let min_vol = 1e-15 * cell_scale.powi(3);
        if !vol.is_finite() || vol <= min_vol {
            inverted_cells.push(cell as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "geometry".into(),
                    reason_code: "inverted_cell".into(),
                    entity_kind: "cell".into(),
                    entity_ids: vec![cell as u32],
                    actual: vol,
                    expected: "> 0.0 signed volume".into(),
                    message: format!("cell {cell} is inverted or degenerate (volume={vol:.6e})"),
                });
            }
        } else if non_convex_plane && !cell_has_missing_face {
            inconclusive_cells.push(cell as u32);
            if witnesses.len() < 16 {
                witnesses.push(ValidationWitness {
                    check: "geometry".into(),
                    reason_code: "validation_inconclusive".into(),
                    entity_kind: "cell".into(),
                    entity_ids: vec![cell as u32],
                    actual: vol,
                    expected: "strictly convex cell".into(),
                    message: format!("cell {cell} is non-convex outside convex validation profile"),
                });
            }
        }
    }

    let check = if !inverted_cells.is_empty() || !failed_faces.is_empty() {
        let mut ids = inverted_cells.clone();
        ids.extend(failed_faces.iter().copied());
        CheckRecord {
            name: "geometry".into(),
            version: 1,
            status: CheckStatus::Fail,
            reason_code: Some("inverted_cell".into()),
            message: format!(
                "{} inverted/degenerate cells and {} invalid faces detected",
                inverted_cells.len(),
                failed_faces.len()
            ),
            entity_ids: ids.into_iter().take(32).collect(),
            metrics: serde_json::json!({
                "inverted_cells": inverted_cells.len(),
                "failed_faces": failed_faces.len(),
            }),
        }
    } else if !inconclusive_faces.is_empty() || !inconclusive_cells.is_empty() {
        let mut ids = inconclusive_cells.clone();
        ids.extend(inconclusive_faces.iter().copied());
        CheckRecord {
            name: "geometry".into(),
            version: 1,
            status: CheckStatus::Inconclusive,
            reason_code: Some("validation_inconclusive".into()),
            message: format!(
                "{} non-planar/concave faces and {} non-convex cells outside convex profile",
                inconclusive_faces.len(),
                inconclusive_cells.len()
            ),
            entity_ids: ids.into_iter().take(32).collect(),
            metrics: serde_json::json!({
                "inconclusive_faces": inconclusive_faces.len(),
                "inconclusive_cells": inconclusive_cells.len(),
            }),
        }
    } else {
        CheckRecord {
            name: "geometry".into(),
            version: 1,
            status: CheckStatus::Pass,
            reason_code: None,
            message: format!("all {n_cells} cells certified positive convex polyhedra"),
            entity_ids: Vec::new(),
            metrics: serde_json::json!({
                "cells_certified": n_cells,
                "faces_certified": n_faces,
            }),
        }
    };

    (check, witnesses, cell_volumes, face_geoms)
}
