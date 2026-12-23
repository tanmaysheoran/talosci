//! Native structural, geometric, intersection, and quality validation for OpenFOAM polyMesh candidates.

use serde::{Deserialize, Serialize};

use crate::cas::{serialize_canonical, Hash};
use crate::polymesh::view::SemanticMeshView;

pub mod geometry;
pub mod intersections;
pub mod quality;
pub mod structure;

/// Independent outcome of a single validation check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Fail,
    Inconclusive,
    NotApplicable,
}

/// Structured check result with reason code, scope, and optional witness entity IDs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckRecord {
    pub name: String,
    pub version: u32,
    pub status: CheckStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    pub message: String,
    #[serde(default)]
    pub entity_ids: Vec<u32>,
    #[serde(default)]
    pub metrics: serde_json::Value,
}

/// Reproducible failure or uncertainty witness for review and 3D focus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationWitness {
    pub check: String,
    pub reason_code: String,
    pub entity_kind: String,
    pub entity_ids: Vec<u32>,
    pub actual: f64,
    pub expected: String,
    pub message: String,
}

/// Geometric quality metrics computed over a validated candidate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QualitySummary {
    pub formula_version: u32,
    pub cell_count: usize,
    pub face_count: usize,
    pub min_signed_volume: f64,
    pub worst_volume_cell: Option<u32>,
    pub min_face_area: f64,
    pub worst_area_face: Option<u32>,
    pub max_non_orthogonality_deg: f64,
    pub worst_non_ortho_face: Option<u32>,
    pub max_skewness: f64,
    pub worst_skewness_face: Option<u32>,
}

/// Complete deterministic validation report for a mesh candidate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub validator_version: u32,
    pub mandatory_status: CheckStatus,
    pub checks: Vec<CheckRecord>,
    pub quality: Option<QualitySummary>,
    pub witnesses: Vec<ValidationWitness>,
    pub intersection_pairs: Vec<(u32, u32)>,
    pub report_digest: Hash,
}

/// Optional quality thresholds enforced by project policy.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QualityThresholds {
    pub max_non_orthogonality_deg: Option<f64>,
    pub max_skewness: Option<f64>,
    pub min_signed_volume: Option<f64>,
}

/// Run the full native mandatory validation suite on a materialized `SemanticMeshView`.
pub fn validate_mesh(
    view: &SemanticMeshView,
    changed_cells: Option<&[u32]>,
    thresholds: Option<&QualityThresholds>,
) -> ValidationReport {
    let mut checks = Vec::new();
    let mut witnesses = Vec::new();

    let (struct_check, struct_witnesses) = structure::check_structure(view);
    let struct_failed = struct_check.status == CheckStatus::Fail;
    checks.push(struct_check);
    witnesses.extend(struct_witnesses);

    let (geom_check, geom_witnesses, cell_volumes, face_areas) = geometry::check_geometry(view);
    checks.push(geom_check);
    witnesses.extend(geom_witnesses);

    let (inter_check, inter_witnesses, intersection_pairs) = if struct_failed {
        (
            CheckRecord {
                name: "spatial_compatibility".into(),
                version: 1,
                status: CheckStatus::NotApplicable,
                reason_code: None,
                message: "skipped spatial checks after structural failure".into(),
                entity_ids: Vec::new(),
                metrics: serde_json::json!({}),
            },
            Vec::new(),
            Vec::new(),
        )
    } else {
        intersections::check_intersections(view, changed_cells)
    };
    checks.push(inter_check);
    witnesses.extend(inter_witnesses);

    let (quality_check, quality_summary, quality_witnesses) =
        quality::compute_quality(view, &cell_volumes, &face_areas, thresholds);
    checks.push(quality_check);
    witnesses.extend(quality_witnesses);

    let mandatory_status = if checks.iter().any(|c| c.status == CheckStatus::Fail) {
        CheckStatus::Fail
    } else if checks.iter().any(|c| c.status == CheckStatus::Inconclusive) {
        CheckStatus::Inconclusive
    } else {
        CheckStatus::Pass
    };

    let digest_payload = (
        "talos-polymesh-validation-v1",
        1u32,
        mandatory_status,
        &checks,
        &quality_summary,
        &witnesses,
    );
    let report_digest = serialize_canonical(&digest_payload)
        .map(|(h, _)| h)
        .unwrap_or(Hash::ZERO);

    ValidationReport {
        validator_version: 1,
        mandatory_status,
        checks,
        quality: quality_summary,
        witnesses,
        intersection_pairs,
        report_digest,
    }
}
