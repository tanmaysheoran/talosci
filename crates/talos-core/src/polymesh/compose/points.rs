//! Exact 24-byte triple coordinate composition preserving verified framing and source attribution.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Result, TalosError};
use crate::polymesh::changes::{PointChangeSet, VertexEditKind};
use crate::polymesh::regions::{MergeRegion, RegionChoice};
use crate::polymesh::revision::SourceAttribution;
use crate::polymesh::view::writer::write_points_with_framing;
use crate::polymesh::view::SemanticMeshView;

/// Compact per-edited-vertex attribution table produced alongside a composed mesh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointCompositionSummary {
    pub point_count: usize,
    pub from_base: usize,
    pub from_ours: usize,
    pub from_theirs: usize,
    pub agreed: usize,
    pub resolved: usize,
    pub unresolved_regions: Vec<String>,
    pub attribution: Vec<(u32, SourceAttribution)>,
}

/// Compose a private `polyMesh` directory for stable-label or verified-permutation point edits.
#[allow(clippy::too_many_arguments)]
pub fn compose_points_dir(
    base_dir: &Path,
    ours_dir: &Path,
    theirs_dir: &Path,
    base: &SemanticMeshView,
    ours: &SemanticMeshView,
    theirs: &SemanticMeshView,
    changes: &PointChangeSet,
    regions: &[MergeRegion],
    region_choices: &BTreeMap<String, RegionChoice>,
    framing_choice: Option<RegionChoice>,
    dest_dir: &Path,
) -> Result<PointCompositionSummary> {
    let mut point_resolution: BTreeMap<u32, RegionChoice> = BTreeMap::new();
    let mut unresolved_regions = Vec::new();

    for region in regions {
        let explicit = region_choices.get(&region.region_id).copied();
        if !region.divergent_points.is_empty() {
            match explicit {
                Some(choice) => {
                    for &p in &region.divergent_points {
                        point_resolution.insert(p, choice);
                    }
                }
                None => unresolved_regions.push(region.region_id.clone()),
            }
        } else if let Some(choice) = explicit {
            for &p in &region.base_points {
                point_resolution.insert(p, choice);
            }
        }
    }

    if changes.framing_conflict && framing_choice.is_none() {
        return Err(TalosError::MergeConflict(
            "conflicting OpenFOAM points framing requires an explicit choice".into(),
        ));
    }
    if !unresolved_regions.is_empty() {
        return Err(TalosError::MergeConflict(format!(
            "{} conflicting mesh regions remain unresolved",
            unresolved_regions.len()
        )));
    }

    let (prefix, suffix) = match framing_choice {
        Some(RegionChoice::Ours) => ours.points.framing(),
        Some(RegionChoice::Theirs) => theirs.points.framing(),
        Some(RegionChoice::Base) => base.points.framing(),
        None => {
            if changes.ours_framing_changed && !changes.theirs_framing_changed {
                ours.points.framing()
            } else if changes.theirs_framing_changed && !changes.ours_framing_changed {
                theirs.points.framing()
            } else if changes.ours_framing_changed && changes.theirs_framing_changed {
                ours.points.framing()
            } else {
                base.points.framing()
            }
        }
    };

    let mut edit_by_point: BTreeMap<u32, usize> = BTreeMap::new();
    for (idx, edit) in changes.edits.iter().enumerate() {
        edit_by_point.insert(edit.base_point, idx);
    }

    let n = base.points.count();
    let mut triples = Vec::with_capacity(n);
    let mut from_base = 0usize;
    let mut from_ours = 0usize;
    let mut from_theirs = 0usize;
    let mut agreed = 0usize;
    let mut resolved = 0usize;
    let mut attribution = Vec::new();

    for p in 0..n {
        let p_u32 = p as u32;
        if let Some(&edit_idx) = edit_by_point.get(&p_u32) {
            let edit = changes.edits[edit_idx];
            if let Some(&choice) = point_resolution.get(&p_u32) {
                let raw = match choice {
                    RegionChoice::Ours => edit.ours_raw,
                    RegionChoice::Theirs => edit.theirs_raw,
                    RegionChoice::Base => edit.base_raw,
                };
                triples.push(raw);
                resolved += 1;
                attribution.push((p_u32, SourceAttribution::Resolved));
            } else {
                match edit.kind {
                    VertexEditKind::OursOnly => {
                        triples.push(edit.ours_raw);
                        from_ours += 1;
                        attribution.push((p_u32, SourceAttribution::Ours));
                    }
                    VertexEditKind::TheirsOnly => {
                        triples.push(edit.theirs_raw);
                        from_theirs += 1;
                        attribution.push((p_u32, SourceAttribution::Theirs));
                    }
                    VertexEditKind::Identical => {
                        triples.push(edit.ours_raw);
                        agreed += 1;
                        attribution.push((p_u32, SourceAttribution::Agreed));
                    }
                    VertexEditKind::Divergent => {
                        return Err(TalosError::MergeConflict(format!(
                            "unresolved divergent point {p_u32}"
                        )));
                    }
                    VertexEditKind::Unchanged => {
                        triples.push(edit.base_raw);
                        from_base += 1;
                    }
                }
            }
        } else {
            triples.push(base.points.raw_triple(p));
            from_base += 1;
        }
    }

    fs::create_dir_all(dest_dir)?;
    for name in ["faces", "owner", "neighbour", "boundary"] {
        let base_file = base_dir.join(name);
        let ours_file = ours_dir.join(name);
        let theirs_file = theirs_dir.join(name);
        let ours_stable = base.faces.raw_bytes() == ours.faces.raw_bytes();
        let theirs_stable = base.faces.raw_bytes() == theirs.faces.raw_bytes();
        let src = match (ours_stable, theirs_stable) {
            (true, true) if fs::read(&base_file)? == fs::read(&ours_file)? => theirs_file,
            (true, _) => ours_file,
            (_, true) => theirs_file,
            _ => base_file,
        };
        fs::copy(src, dest_dir.join(name))?;
    }
    write_points_with_framing(
        prefix,
        suffix,
        triples.iter().copied(),
        &dest_dir.join("points"),
    )?;

    let reopened = SemanticMeshView::open(dest_dir).map_err(|err| {
        TalosError::InvalidOperation(format!("composed points output failed re-read: {err}"))
    })?;
    if reopened.points.count() != n {
        return Err(TalosError::InvalidOperation(
            "composed points count disagrees with base".into(),
        ));
    }
    for (p, expected) in triples.iter().enumerate() {
        if reopened.points.raw_triple(p) != *expected {
            return Err(TalosError::InvalidOperation(format!(
                "composed point {p} byte verification failed"
            )));
        }
    }

    Ok(PointCompositionSummary {
        point_count: n,
        from_base,
        from_ours,
        from_theirs,
        agreed,
        resolved,
        unresolved_regions,
        attribution,
    })
}
