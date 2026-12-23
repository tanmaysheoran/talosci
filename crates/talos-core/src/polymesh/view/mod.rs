//! Strict read-only semantic views and framing ranges for OpenFOAM binary `polyMesh` files.

use std::ops::Range;
use std::path::Path;

use memmap2::Mmap;

use crate::polymesh::foam::{bad, word_at, Result};
use crate::polymesh::revision::{CapabilityStatus, MeshCapabilities};

pub mod boundary;
pub mod header;
pub mod incidence;
pub mod writer;

#[cfg(test)]
mod tests;

pub use boundary::{BoundaryPatch, BoundaryView};
pub use header::StrictHeader;
pub use incidence::{CellAdjacency, IncidenceView, NeighbourPadding};

use header::{map_readonly, require_binary_header, StrictTokens};

/// Memory-mapped read-only view of an OpenFOAM binary `points` file.
pub struct PointsView {
    map: Mmap,
    pub header: StrictHeader,
    pub payload: Range<usize>,
    count: usize,
}

impl PointsView {
    pub fn open(path: &Path) -> Result<Self> {
        let map = map_readonly(path)?;
        let mut tokens = StrictTokens::new(&map);
        let header = require_binary_header(&mut tokens, "points", &["vectorField", "pointField"])?;
        let count = tokens.open_list()?;
        let payload = tokens.take_binary(count, 24)?;
        tokens.expect(")")?;
        tokens.expect_end()?;
        Ok(Self {
            map,
            header,
            payload,
            count,
        })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn framing(&self) -> (&[u8], &[u8]) {
        (
            &self.map[..self.payload.start],
            &self.map[self.payload.end..],
        )
    }

    pub fn raw_bytes(&self) -> &[u8] {
        &self.map
    }

    pub fn payload_bytes(&self) -> &[u8] {
        &self.map[self.payload.clone()]
    }

    pub fn raw_triple(&self, index: usize) -> [u8; 24] {
        let start = self.payload.start + index * 24;
        self.map[start..start + 24].try_into().unwrap()
    }

    pub fn point(&self, index: usize) -> [f64; 3] {
        let raw = self.raw_triple(index);
        [
            f64::from_le_bytes(raw[0..8].try_into().unwrap()),
            f64::from_le_bytes(raw[8..16].try_into().unwrap()),
            f64::from_le_bytes(raw[16..24].try_into().unwrap()),
        ]
    }

    pub fn iter_blocks(&self, block_points: usize) -> impl Iterator<Item = (usize, &[u8])> {
        let step = block_points.max(1) * 24;
        self.payload_bytes()
            .chunks(step)
            .enumerate()
            .map(move |(idx, chunk)| (idx * block_points.max(1), chunk))
    }
}

/// Memory-mapped read-only view of an OpenFOAM binary `faces` file.
pub struct FacesView {
    map: Mmap,
    pub header: StrictHeader,
    offsets: Range<usize>,
    labels: Range<usize>,
    face_count: usize,
    label_count: usize,
}

impl FacesView {
    pub fn open(path: &Path, n_points: usize) -> Result<Self> {
        let map = map_readonly(path)?;
        let mut tokens = StrictTokens::new(&map);
        let header = require_binary_header(&mut tokens, "faces", &["faceCompactList"])?;
        let offset_count = tokens.open_list()?;
        let offsets = tokens.take_binary(offset_count, 4)?;
        tokens.expect(")")?;
        let label_count = tokens.open_list()?;
        let labels = tokens.take_binary(label_count, 4)?;
        tokens.expect(")")?;
        tokens.expect_end()?;
        if offset_count == 0 {
            return Err(bad("faces offset list must be non-empty"));
        }
        let face_count = offset_count - 1;
        let offset_bytes = &map[offsets.clone()];
        let label_bytes = &map[labels.clone()];
        if word_at(offset_bytes, 0) != 0
            || word_at(offset_bytes, face_count) as usize != label_count
        {
            return Err(bad("faces compact offsets must span 0..label_count"));
        }
        let mut prev = 0usize;
        for f in 0..face_count {
            let next = word_at(offset_bytes, f + 1) as usize;
            if next < prev || next - prev < 3 || next > label_count {
                return Err(bad(format!("face {f} has invalid span {prev}..{next}")));
            }
            for k in prev..next {
                let v = word_at(label_bytes, k) as usize;
                if v >= n_points {
                    return Err(bad(format!("face {f} references out-of-range point {v}")));
                }
                for j in prev..k {
                    if word_at(label_bytes, j) as usize == v {
                        return Err(bad(format!("face {f} repeats vertex {v}")));
                    }
                }
            }
            prev = next;
        }
        Ok(Self {
            map,
            header,
            offsets,
            labels,
            face_count,
            label_count,
        })
    }

    pub fn face_count(&self) -> usize {
        self.face_count
    }

    pub fn label_count(&self) -> usize {
        self.label_count
    }

    pub fn raw_bytes(&self) -> &[u8] {
        &self.map
    }

    pub fn framing(&self) -> [&[u8]; 3] {
        [
            &self.map[..self.offsets.start],
            &self.map[self.offsets.end..self.labels.start],
            &self.map[self.labels.end..],
        ]
    }

    pub fn face_range(&self, face: usize) -> Range<usize> {
        let off = &self.map[self.offsets.clone()];
        let start = word_at(off, face) as usize;
        let end = word_at(off, face + 1) as usize;
        start..end
    }

    pub fn face_vertices(&self, face: usize) -> Vec<u32> {
        let range = self.face_range(face);
        let labels = &self.map[self.labels.clone()];
        range.map(|idx| word_at(labels, idx)).collect()
    }

    pub fn face_vertex_at(&self, label_index: usize) -> u32 {
        word_at(&self.map[self.labels.clone()], label_index)
    }
}

/// Complete read-only semantic view of a materialized OpenFOAM `polyMesh` directory.
pub struct SemanticMeshView {
    pub points: PointsView,
    pub faces: FacesView,
    pub boundary: BoundaryView,
    pub incidence: IncidenceView,
}

impl SemanticMeshView {
    pub fn open(dir: &Path) -> Result<Self> {
        let points = PointsView::open(&dir.join("points"))?;
        let faces = FacesView::open(&dir.join("faces"), points.count())?;
        let boundary = BoundaryView::open(&dir.join("boundary"), faces.face_count())?;
        let internal = boundary.internal_faces(faces.face_count());
        let incidence = IncidenceView::open(dir, faces.face_count(), internal)?;
        Ok(Self {
            points,
            faces,
            boundary,
            incidence,
        })
    }

    /// Assess independent capabilities for this mesh without requiring a writer or external solver.
    pub fn capabilities(&self, has_recipe: bool) -> MeshCapabilities {
        let coupled = self.boundary.has_coupled_or_unknown_patches();
        let coupled_reason = if coupled {
            CapabilityStatus::Unavailable {
                reason: "mesh contains coupled or unsupported boundary patch types".into(),
            }
        } else {
            CapabilityStatus::Available
        };
        MeshCapabilities {
            restore_bytes: CapabilityStatus::Available,
            inspect_topology: CapabilityStatus::Available,
            prove_stable_labels: coupled_reason.clone(),
            write_point_motion: coupled_reason.clone(),
            remap_addressing: coupled_reason.clone(),
            validate_geometry: coupled_reason,
            run_recipe: if has_recipe {
                CapabilityStatus::Available
            } else {
                CapabilityStatus::Unavailable {
                    reason: "no verified generation recipe attached".into(),
                }
            },
        }
    }
}

/// Assess capabilities for a directory that may not satisfy the strict semantic subset.
pub fn probe_capabilities(
    dir: &Path,
    has_recipe: bool,
) -> (Option<SemanticMeshView>, MeshCapabilities) {
    match SemanticMeshView::open(dir) {
        Ok(view) => {
            let caps = view.capabilities(has_recipe);
            (Some(view), caps)
        }
        Err(err) => {
            let unavail = CapabilityStatus::Unavailable {
                reason: err.to_string(),
            };
            (
                None,
                MeshCapabilities {
                    restore_bytes: CapabilityStatus::Available,
                    inspect_topology: unavail.clone(),
                    prove_stable_labels: unavail.clone(),
                    write_point_motion: unavail.clone(),
                    remap_addressing: unavail.clone(),
                    validate_geometry: unavail,
                    run_recipe: if has_recipe {
                        CapabilityStatus::Available
                    } else {
                        CapabilityStatus::Unavailable {
                            reason: "no verified generation recipe attached".into(),
                        }
                    },
                },
            )
        }
    }
}
