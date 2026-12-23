//! OpenFOAM `boundary` patch parser preserving full patch metadata, coupling classification, and raw slices.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::polymesh::foam::{bad, Result};
use crate::polymesh::view::header::{parse_strict_header, StrictHeader, StrictTokens};

const COUPLED_PATCH_TYPES: &[&str] = &[
    "cyclic",
    "cyclicAMI",
    "cyclicACMI",
    "cyclicSlip",
    "jumpCyclic",
    "jumpCyclicAMI",
    "processor",
    "processorCyclic",
    "mappedWall",
    "mappedPatch",
    "overset",
];

const SUPPORTED_ORDINARY_PATCH_TYPES: &[&str] = &[
    "wall",
    "patch",
    "empty",
    "symmetry",
    "symmetryPlane",
    "wedge",
];

/// Preserved boundary patch metadata including type and coupling classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundaryPatch {
    pub name: String,
    pub patch_type: String,
    pub start_face: usize,
    pub n_faces: usize,
    pub coupled: bool,
    pub supported_ordinary: bool,
    pub extra_keys: BTreeMap<String, String>,
    pub raw_slice: Range<usize>,
}

/// Parsed view of an OpenFOAM `boundary` file preserving exact unmodified bytes.
pub struct BoundaryView {
    raw: Vec<u8>,
    pub header: StrictHeader,
    pub patches: Vec<BoundaryPatch>,
}

impl BoundaryView {
    pub fn open(path: &Path, expected_faces: usize) -> Result<Self> {
        let raw = fs::read(path)?;
        let mut tokens = StrictTokens::new(&raw);
        let header = parse_strict_header(&mut tokens, "boundary", &["polyBoundaryMesh"])?;
        if !matches!(header.format.as_str(), "ascii" | "binary") {
            return Err(bad("unsupported boundary format"));
        }
        let count = tokens.open_list()?;
        let mut patches = Vec::<BoundaryPatch>::with_capacity(count);
        let mut names = BTreeSet::new();
        for _ in 0..count {
            let (name, name_span) = tokens.token()?;
            if !names.insert(name.to_string()) {
                return Err(bad(format!("duplicate boundary patch {name:?}")));
            }
            tokens.expect("{")?;
            let mut start_face = None;
            let mut n_faces = None;
            let mut patch_type = None;
            let mut extra_keys = BTreeMap::new();
            let end_offset;
            loop {
                let (key, span) = tokens.token()?;
                if key == "}" {
                    end_offset = span.end;
                    break;
                }
                match key {
                    "startFace" => {
                        start_face = Some(tokens.count()?);
                        tokens.expect(";")?;
                    }
                    "nFaces" => {
                        n_faces = Some(tokens.count()?);
                        tokens.expect(";")?;
                    }
                    "type" => {
                        let (val, _) = tokens.token()?;
                        patch_type = Some(val.to_string());
                        tokens.expect(";")?;
                    }
                    other => {
                        let mut parts = Vec::new();
                        loop {
                            let (tok, _) = tokens.token()?;
                            if tok == ";" {
                                break;
                            }
                            parts.push(tok.to_string());
                        }
                        extra_keys.insert(other.to_string(), parts.join(" "));
                    }
                }
            }
            let start_face =
                start_face.ok_or_else(|| bad(format!("patch {name:?} missing startFace")))?;
            let n_faces = n_faces.ok_or_else(|| bad(format!("patch {name:?} missing nFaces")))?;
            let patch_type =
                patch_type.ok_or_else(|| bad(format!("patch {name:?} missing type")))?;
            if let Some(prev) = patches.last() {
                if prev.start_face + prev.n_faces != start_face {
                    return Err(bad(format!("noncontiguous boundary patch {name:?}")));
                }
            }
            let coupled = COUPLED_PATCH_TYPES.contains(&patch_type.as_str());
            let supported_ordinary = SUPPORTED_ORDINARY_PATCH_TYPES.contains(&patch_type.as_str());
            patches.push(BoundaryPatch {
                name: name.to_string(),
                patch_type,
                start_face,
                n_faces,
                coupled,
                supported_ordinary,
                extra_keys,
                raw_slice: name_span.start..end_offset,
            });
        }
        tokens.expect(")")?;
        tokens.expect_end()?;
        if let Some(last) = patches.last() {
            if last.start_face + last.n_faces != expected_faces {
                return Err(bad("boundary patches do not terminate at total face count"));
            }
        }
        Ok(Self {
            raw,
            header,
            patches,
        })
    }

    pub fn internal_faces(&self, total_faces: usize) -> usize {
        self.patches.first().map_or(total_faces, |p| p.start_face)
    }

    pub fn raw_bytes(&self) -> &[u8] {
        &self.raw
    }

    pub fn has_coupled_or_unknown_patches(&self) -> bool {
        self.patches
            .iter()
            .any(|p| p.coupled || !p.supported_ordinary)
    }

    pub fn patch_for_face(&self, face: usize) -> Option<&BoundaryPatch> {
        let idx = self
            .patches
            .partition_point(|p| p.start_face + p.n_faces <= face);
        self.patches
            .get(idx)
            .filter(|p| face >= p.start_face && face < p.start_face + p.n_faces)
    }
}
