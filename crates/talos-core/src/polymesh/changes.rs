//! Exact three-way coordinate change extraction in base entity space.

use serde::{Deserialize, Serialize};

use crate::polymesh::correspondence::SideCorrespondence;
use crate::polymesh::revision::EditCounts;
use crate::polymesh::view::SemanticMeshView;

/// Exact classification of a single vertex's 24-byte XYZ triple across B, O, and T.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VertexEditKind {
    Unchanged,
    OursOnly,
    TheirsOnly,
    Identical,
    Divergent,
}

/// Complete bit-exact coordinate record for one changed base vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexDiff {
    pub base_point: u32,
    pub kind: VertexEditKind,
    pub base_raw: [u8; 24],
    pub ours_raw: [u8; 24],
    pub theirs_raw: [u8; 24],
}

/// Full three-way point edit summary in base entity space.
#[derive(Debug, Clone)]
pub struct PointChangeSet {
    pub counts: EditCounts,
    pub edits: Vec<VertexDiff>,
    pub ours_framing_changed: bool,
    pub theirs_framing_changed: bool,
    pub framing_conflict: bool,
    pub side_selection: Vec<VertexEditKind>,
}

/// Compute exact bit-level three-way point differences using verified correspondences.
pub fn diff_points(
    base: &SemanticMeshView,
    ours: &SemanticMeshView,
    theirs: &SemanticMeshView,
    corr_ours: &SideCorrespondence,
    corr_theirs: &SideCorrespondence,
) -> Option<PointChangeSet> {
    let n = base.points.count();
    let mut counts = EditCounts::default();
    let mut edits = Vec::new();
    let mut side_selection = vec![VertexEditKind::Unchanged; n];

    for (p, slot) in side_selection.iter_mut().enumerate().take(n) {
        let o_idx = corr_ours.map_point(p)?;
        let t_idx = corr_theirs.map_point(p)?;
        let b_raw = base.points.raw_triple(p);
        let o_raw = ours.points.raw_triple(o_idx);
        let t_raw = theirs.points.raw_triple(t_idx);

        let kind = if o_raw == t_raw {
            if o_raw == b_raw {
                counts.unchanged += 1;
                VertexEditKind::Unchanged
            } else {
                counts.identical += 1;
                VertexEditKind::Identical
            }
        } else if o_raw == b_raw {
            counts.theirs_only += 1;
            VertexEditKind::TheirsOnly
        } else if t_raw == b_raw {
            counts.ours_only += 1;
            VertexEditKind::OursOnly
        } else {
            counts.divergent += 1;
            VertexEditKind::Divergent
        };

        *slot = kind;
        if kind != VertexEditKind::Unchanged {
            edits.push(VertexDiff {
                base_point: p as u32,
                kind,
                base_raw: b_raw,
                ours_raw: o_raw,
                theirs_raw: t_raw,
            });
        }
    }

    let b_frame = base.points.framing();
    let o_frame = ours.points.framing();
    let t_frame = theirs.points.framing();
    let ours_framing_changed = o_frame != b_frame;
    let theirs_framing_changed = t_frame != b_frame;
    let framing_conflict = ours_framing_changed && theirs_framing_changed && o_frame != t_frame;

    Some(PointChangeSet {
        counts,
        edits,
        ours_framing_changed,
        theirs_framing_changed,
        framing_conflict,
        side_selection,
    })
}

/// Convert a 24-byte little-endian coordinate triple to `[f64; 3]`.
pub fn decode_triple(raw: &[u8; 24]) -> [f64; 3] {
    [
        f64::from_le_bytes(raw[0..8].try_into().unwrap()),
        f64::from_le_bytes(raw[8..16].try_into().unwrap()),
        f64::from_le_bytes(raw[16..24].try_into().unwrap()),
    ]
}
