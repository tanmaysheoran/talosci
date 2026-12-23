//! Entity correspondence proofs establishing `B -> side` identity before measuring edits.

use serde::{Deserialize, Serialize};

use crate::polymesh::view::SemanticMeshView;

/// Kind of correspondence established between base and side meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityProofKind {
    StableLabels,
    VerifiedPermutation,
    LocalTopology,
    GlobalRemesh,
    Ambiguous,
    Unsupported,
}

/// Complete verified correspondence result for one side relative to the common base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideCorrespondence {
    pub kind: IdentityProofKind,
    pub point_base_to_side: Option<Vec<u32>>,
    pub point_side_to_base: Option<Vec<u32>>,
    pub face_base_to_side: Option<Vec<u32>>,
    pub cell_base_to_side: Option<Vec<u32>>,
    pub framing_only_changed: bool,
    pub reason_codes: Vec<String>,
    pub notes: Vec<String>,
}

impl SideCorrespondence {
    pub fn unsupported(reason_code: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            kind: IdentityProofKind::Unsupported,
            point_base_to_side: None,
            point_side_to_base: None,
            face_base_to_side: None,
            cell_base_to_side: None,
            framing_only_changed: false,
            reason_codes: vec![reason_code.into()],
            notes: vec![note.into()],
        }
    }

    pub fn ambiguous(reason_code: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            kind: IdentityProofKind::Ambiguous,
            point_base_to_side: None,
            point_side_to_base: None,
            face_base_to_side: None,
            cell_base_to_side: None,
            framing_only_changed: false,
            reason_codes: vec![reason_code.into()],
            notes: vec![note.into()],
        }
    }

    /// Return the side point index corresponding to `base_point`, if mapped.
    pub fn map_point(&self, base_point: usize) -> Option<usize> {
        match self.kind {
            IdentityProofKind::StableLabels => Some(base_point),
            IdentityProofKind::VerifiedPermutation => self
                .point_base_to_side
                .as_ref()
                .and_then(|m| m.get(base_point))
                .map(|&v| v as usize),
            _ => None,
        }
    }
}

/// Prove whether `side` has exact stable entity labels relative to `base` (Path A).
pub fn prove_stable_labels(base: &SemanticMeshView, side: &SemanticMeshView) -> SideCorrespondence {
    if base.boundary.has_coupled_or_unknown_patches()
        || side.boundary.has_coupled_or_unknown_patches()
    {
        return SideCorrespondence::unsupported(
            "unsupported_format",
            "coupled or unsupported boundary patch types block automatic label proof",
        );
    }
    for i in 0..base.points.count() {
        if !base.points.point(i).iter().all(|v| v.is_finite()) {
            return SideCorrespondence::unsupported(
                "unsupported_format",
                format!("non-finite base coordinate at vertex {i}"),
            );
        }
    }
    for i in 0..side.points.count() {
        if !side.points.point(i).iter().all(|v| v.is_finite()) {
            return SideCorrespondence::unsupported(
                "unsupported_format",
                format!("non-finite side coordinate at vertex {i}"),
            );
        }
    }

    if base.points.count() != side.points.count()
        || base.faces.face_count() != side.faces.face_count()
        || base.faces.label_count() != side.faces.label_count()
        || base.incidence.cell_count() != side.incidence.cell_count()
        || base.incidence.internal_faces() != side.incidence.internal_faces()
    {
        return SideCorrespondence {
            kind: IdentityProofKind::GlobalRemesh,
            point_base_to_side: None,
            point_side_to_base: None,
            face_base_to_side: None,
            cell_base_to_side: None,
            framing_only_changed: false,
            reason_codes: vec!["topology_changed".into()],
            notes: vec!["entity counts differ from base".into()],
        };
    }

    let bytes_identical = base.faces.raw_bytes() == side.faces.raw_bytes()
        && base.incidence.owner_raw_bytes() == side.incidence.owner_raw_bytes()
        && base.incidence.neighbour_raw_bytes() == side.incidence.neighbour_raw_bytes()
        && base.boundary.raw_bytes() == side.boundary.raw_bytes();

    if bytes_identical {
        return SideCorrespondence {
            kind: IdentityProofKind::StableLabels,
            point_base_to_side: None,
            point_side_to_base: None,
            face_base_to_side: None,
            cell_base_to_side: None,
            framing_only_changed: false,
            reason_codes: Vec::new(),
            notes: vec!["byte-identical topology, incidence, and boundary".into()],
        };
    }

    if !patches_equivalent(base, side) {
        return SideCorrespondence {
            kind: IdentityProofKind::GlobalRemesh,
            point_base_to_side: None,
            point_side_to_base: None,
            face_base_to_side: None,
            cell_base_to_side: None,
            framing_only_changed: false,
            reason_codes: vec!["topology_changed".into()],
            notes: vec!["boundary patch definitions differ from base".into()],
        };
    }

    for f in 0..base.faces.face_count() {
        if base.faces.face_vertices(f) != side.faces.face_vertices(f)
            || base.incidence.owner(f) != side.incidence.owner(f)
            || base.incidence.neighbour(f) != side.incidence.neighbour(f)
        {
            return SideCorrespondence {
                kind: IdentityProofKind::GlobalRemesh,
                point_base_to_side: None,
                point_side_to_base: None,
                face_base_to_side: None,
                cell_base_to_side: None,
                framing_only_changed: false,
                reason_codes: vec!["topology_changed".into()],
                notes: vec![format!("face or incidence mismatch starting at face {f}")],
            };
        }
    }

    SideCorrespondence {
        kind: IdentityProofKind::StableLabels,
        point_base_to_side: None,
        point_side_to_base: None,
        face_base_to_side: None,
        cell_base_to_side: None,
        framing_only_changed: true,
        reason_codes: Vec::new(),
        notes: vec!["parsed topology equivalence verified across framing difference".into()],
    }
}

pub(crate) fn patches_equivalent(base: &SemanticMeshView, side: &SemanticMeshView) -> bool {
    if base.boundary.patches.len() != side.boundary.patches.len() {
        return false;
    }
    base.boundary
        .patches
        .iter()
        .zip(&side.boundary.patches)
        .all(|(a, b)| {
            a.name == b.name
                && a.patch_type == b.patch_type
                && a.start_face == b.start_face
                && a.n_faces == b.n_faces
                && a.extra_keys == b.extra_keys
        })
}
