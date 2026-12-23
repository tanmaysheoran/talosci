//! Geometric mesh quality metrics (volume, area, non-orthogonality, skewness) and hardened `checkMesh` parsing.

use crate::polymesh::validation::geometry::{cross, dot, norm, sub, FaceGeom};
use crate::polymesh::validation::{
    CheckRecord, CheckStatus, QualitySummary, QualityThresholds, ValidationWitness,
};
use crate::polymesh::view::SemanticMeshView;

fn compute_cell_centroids(
    view: &SemanticMeshView,
    face_geoms: &[Option<FaceGeom>],
) -> Vec<[f64; 3]> {
    let n_cells = view.incidence.cell_count();
    let adj = view.incidence.build_cell_faces();
    let mut centroids = Vec::with_capacity(n_cells);

    for cell in 0..n_cells {
        let faces = adj.cell_faces(cell);
        let mut sum = [0.0; 3];
        let mut weight = 0.0;
        for &f_u32 in faces {
            if let Some(fg) = &face_geoms[f_u32 as usize] {
                sum[0] += fg.centroid[0] * fg.area;
                sum[1] += fg.centroid[1] * fg.area;
                sum[2] += fg.centroid[2] * fg.area;
                weight += fg.area;
            }
        }
        if weight > 0.0 {
            centroids.push([sum[0] / weight, sum[1] / weight, sum[2] / weight]);
        } else {
            centroids.push([0.0; 3]);
        }
    }
    centroids
}

/// Compute versioned mesh quality metrics and check optional policy thresholds.
pub(crate) fn compute_quality(
    view: &SemanticMeshView,
    cell_volumes: &[f64],
    face_geoms: &[Option<FaceGeom>],
    thresholds: Option<&QualityThresholds>,
) -> (CheckRecord, Option<QualitySummary>, Vec<ValidationWitness>) {
    let n_cells = view.incidence.cell_count();
    let n_faces = view.faces.face_count();
    let mut min_vol = f64::INFINITY;
    let mut worst_vol_cell = None;
    for (c, &v) in cell_volumes.iter().enumerate() {
        if v < min_vol {
            min_vol = v;
            worst_vol_cell = Some(c as u32);
        }
    }
    if min_vol == f64::INFINITY {
        min_vol = 0.0;
    }

    let mut min_area = f64::INFINITY;
    let mut worst_area_face = None;
    for (f, fg) in face_geoms.iter().enumerate() {
        if let Some(geom) = fg {
            if geom.area < min_area {
                min_area = geom.area;
                worst_area_face = Some(f as u32);
            }
        }
    }
    if min_area == f64::INFINITY {
        min_area = 0.0;
    }

    let centroids = compute_cell_centroids(view, face_geoms);
    let mut max_non_ortho = 0.0_f64;
    let mut worst_non_ortho_face = None;
    let mut max_skewness = 0.0_f64;
    let mut worst_skewness_face = None;
    let mut undefined_direction = false;

    for (f, fg_opt) in face_geoms
        .iter()
        .enumerate()
        .take(view.incidence.internal_faces())
    {
        let Some(fg) = fg_opt else {
            continue;
        };
        let own = view.incidence.owner(f) as usize;
        let nei = view.incidence.neighbour(f).unwrap() as usize;
        let d = sub(centroids[nei], centroids[own]);
        let d_norm = norm(d);
        if !d_norm.is_finite() || d_norm <= 1e-18 {
            undefined_direction = true;
            continue;
        }
        let s = fg.area_vec;
        let angle_deg = norm(cross(s, d)).atan2(dot(s, d)).to_degrees();
        if angle_deg > max_non_ortho {
            max_non_ortho = angle_deg;
            worst_non_ortho_face = Some(f as u32);
        }
        let denom = dot(fg.unit_normal, d);
        if denom.abs() > 1e-18 {
            let t = dot(fg.unit_normal, sub(fg.centroid, centroids[own])) / denom;
            let intersection = [
                centroids[own][0] + t * d[0],
                centroids[own][1] + t * d[1],
                centroids[own][2] + t * d[2],
            ];
            let skew = norm(sub(fg.centroid, intersection)) / d_norm;
            if skew.is_finite() && skew > max_skewness {
                max_skewness = skew;
                worst_skewness_face = Some(f as u32);
            }
        }
    }

    let summary = QualitySummary {
        formula_version: 1,
        cell_count: n_cells,
        face_count: n_faces,
        min_signed_volume: min_vol,
        worst_volume_cell: worst_vol_cell,
        min_face_area: min_area,
        worst_area_face,
        max_non_orthogonality_deg: max_non_ortho,
        worst_non_ortho_face,
        max_skewness,
        worst_skewness_face,
    };

    let mut witnesses = Vec::new();
    let mut failed_entities = Vec::new();
    if let Some(limits) = thresholds {
        if let Some(max_no) = limits.max_non_orthogonality_deg {
            if max_non_ortho > max_no {
                if let Some(f) = worst_non_ortho_face {
                    failed_entities.push(f);
                }
                witnesses.push(ValidationWitness {
                    check: "quality".into(),
                    reason_code: "quality_failed".into(),
                    entity_kind: "face".into(),
                    entity_ids: worst_non_ortho_face.into_iter().collect(),
                    actual: max_non_ortho,
                    expected: format!("<= {max_no} deg"),
                    message: format!(
                        "maximum non-orthogonality {max_non_ortho:.2} deg exceeds policy limit {max_no:.2} deg"
                    ),
                });
            }
        }
        if let Some(max_sk) = limits.max_skewness {
            if max_skewness > max_sk {
                if let Some(f) = worst_skewness_face {
                    failed_entities.push(f);
                }
                witnesses.push(ValidationWitness {
                    check: "quality".into(),
                    reason_code: "quality_failed".into(),
                    entity_kind: "face".into(),
                    entity_ids: worst_skewness_face.into_iter().collect(),
                    actual: max_skewness,
                    expected: format!("<= {max_sk}"),
                    message: format!(
                        "maximum skewness {max_skewness:.4} exceeds policy limit {max_sk:.4}"
                    ),
                });
            }
        }
        if let Some(min_v) = limits.min_signed_volume {
            if min_vol < min_v {
                if let Some(c) = worst_vol_cell {
                    failed_entities.push(c);
                }
                witnesses.push(ValidationWitness {
                    check: "quality".into(),
                    reason_code: "quality_failed".into(),
                    entity_kind: "cell".into(),
                    entity_ids: worst_vol_cell.into_iter().collect(),
                    actual: min_vol,
                    expected: format!(">= {min_v}"),
                    message: format!(
                        "minimum signed volume {min_vol:.6e} is below policy limit {min_v:.6e}"
                    ),
                });
            }
        }
    }

    let check = if !witnesses.is_empty() {
        CheckRecord {
            name: "quality".into(),
            version: 1,
            status: CheckStatus::Fail,
            reason_code: Some("quality_failed".into()),
            message: format!("{} policy quality thresholds violated", witnesses.len()),
            entity_ids: failed_entities,
            metrics: serde_json::to_value(&summary).unwrap_or_default(),
        }
    } else if undefined_direction {
        CheckRecord {
            name: "quality".into(),
            version: 1,
            status: CheckStatus::Inconclusive,
            reason_code: Some("validation_inconclusive".into()),
            message: "undefined owner-to-neighbour centroid vector during quality check".into(),
            entity_ids: Vec::new(),
            metrics: serde_json::to_value(&summary).unwrap_or_default(),
        }
    } else {
        CheckRecord {
            name: "quality".into(),
            version: 1,
            status: CheckStatus::Pass,
            reason_code: None,
            message: format!(
                "min volume={min_vol:.4e}, max non-ortho={max_non_ortho:.2} deg, max skewness={max_skewness:.4}"
            ),
            entity_ids: Vec::new(),
            metrics: serde_json::to_value(&summary).unwrap_or_default(),
        }
    };

    (check, Some(summary), witnesses)
}

/// Hardened `checkMesh` stdout parser refusing absent required metrics instead of defaulting to zero.
pub fn parse_checkmesh_strict(stdout: &str, exit_code: i32) -> CheckRecord {
    if exit_code != 0 {
        return CheckRecord {
            name: "check_mesh".into(),
            version: 1,
            status: CheckStatus::Fail,
            reason_code: Some("quality_failed".into()),
            message: format!("checkMesh exited with status {exit_code}"),
            entity_ids: Vec::new(),
            metrics: serde_json::json!({ "exit_code": exit_code }),
        };
    }
    let mesh_ok = stdout.contains("Mesh OK.");
    let failed_checks = stdout.contains("Failed ") && stdout.contains(" mesh checks");
    let extract_after = |needle: &str| -> Option<f64> {
        let pos = stdout.find(needle)?;
        let tail = stdout[pos + needle.len()..].trim_start();
        let tok: String = tail
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
            .collect();
        tok.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    let max_non_ortho = extract_after("Mesh non-orthogonality Max:");
    let max_skewness = extract_after("Max skewness =");
    if failed_checks {
        return CheckRecord {
            name: "check_mesh".into(),
            version: 1,
            status: CheckStatus::Fail,
            reason_code: Some("quality_failed".into()),
            message: "checkMesh reported failed mesh checks".into(),
            entity_ids: Vec::new(),
            metrics: serde_json::json!({
                "max_non_orthogonality_deg": max_non_ortho,
                "max_skewness": max_skewness,
            }),
        };
    }
    if !mesh_ok || max_non_ortho.is_none() || max_skewness.is_none() {
        return CheckRecord {
            name: "check_mesh".into(),
            version: 1,
            status: CheckStatus::Inconclusive,
            reason_code: Some("validation_inconclusive".into()),
            message: "checkMesh output missing expected metrics or Mesh OK confirmation".into(),
            entity_ids: Vec::new(),
            metrics: serde_json::json!({
                "mesh_ok": mesh_ok,
                "max_non_orthogonality_deg": max_non_ortho,
                "max_skewness": max_skewness,
            }),
        };
    }
    CheckRecord {
        name: "check_mesh".into(),
        version: 1,
        status: CheckStatus::Pass,
        reason_code: None,
        message: "checkMesh passed with recognized metrics".into(),
        entity_ids: Vec::new(),
        metrics: serde_json::json!({
            "max_non_orthogonality_deg": max_non_ortho,
            "max_skewness": max_skewness,
        }),
    }
}
