//! Memory-mapped OpenFOAM `owner` and `neighbour` incidence views and compact CSR cell adjacency.

use std::ops::Range;
use std::path::Path;

use memmap2::Mmap;
use serde::{Deserialize, Serialize};

use crate::polymesh::foam::{bad, word_at, Bits, Result, NONE};
use crate::polymesh::view::header::{
    map_readonly, require_binary_header, StrictHeader, StrictTokens,
};

/// Padding convention recorded by an OpenFOAM `neighbour` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeighbourPadding {
    InternalOnly,
    PaddedNegOne,
}

/// Compact CSR cell-to-face adjacency table avoiding per-cell heap allocations.
pub struct CellAdjacency {
    pub offsets: Vec<u32>,
    pub faces: Vec<u32>,
}

impl CellAdjacency {
    pub fn cell_faces(&self, cell: usize) -> &[u32] {
        let start = self.offsets[cell] as usize;
        let end = self.offsets[cell + 1] as usize;
        &self.faces[start..end]
    }
}

/// Memory-mapped read-only view of OpenFOAM `owner` and `neighbour` files.
pub struct IncidenceView {
    owner_map: Mmap,
    owner_range: Range<usize>,
    neighbour_map: Mmap,
    neighbour_range: Range<usize>,
    pub owner_header: StrictHeader,
    pub neighbour_header: StrictHeader,
    pub padding: NeighbourPadding,
    internal_faces: usize,
    face_count: usize,
    cell_count: usize,
}

fn parse_note_cells(note: Option<&str>) -> Result<Option<usize>> {
    let mut pairs = note.unwrap_or("").split_ascii_whitespace();
    while let Some(word) = pairs.next() {
        if let Some(after) = word.strip_prefix("nCells:") {
            let value = if after.is_empty() {
                pairs.next().unwrap_or("")
            } else {
                after
            };
            let parsed = value
                .trim_end_matches([',', ';'])
                .parse::<usize>()
                .map_err(|_| bad(format!("invalid nCells note {value:?}")))?;
            return Ok(Some(parsed));
        }
    }
    Ok(None)
}

fn open_label_list(path: &Path, object: &str) -> Result<(Mmap, Range<usize>, StrictHeader)> {
    let map = map_readonly(path)?;
    let mut tokens = StrictTokens::new(&map);
    let header = require_binary_header(&mut tokens, object, &["labelList", "labelIOList"])?;
    let count = tokens.open_list()?;
    let range = tokens.take_binary(count, 4)?;
    tokens.expect(")")?;
    tokens.expect_end()?;
    Ok((map, range, header))
}

impl IncidenceView {
    pub fn open(dir: &Path, face_count: usize, internal_faces: usize) -> Result<Self> {
        let (owner_map, owner_range, owner_header) = open_label_list(&dir.join("owner"), "owner")?;
        let (neighbour_map, neighbour_range, neighbour_header) =
            open_label_list(&dir.join("neighbour"), "neighbour")?;
        let owner_len = owner_range.len() / 4;
        let neighbour_len = neighbour_range.len() / 4;
        if owner_len != face_count || internal_faces > face_count {
            return Err(bad("owner count disagrees with faces"));
        }
        let padding = if neighbour_len == internal_faces {
            NeighbourPadding::InternalOnly
        } else if neighbour_len == face_count {
            NeighbourPadding::PaddedNegOne
        } else {
            return Err(bad(
                "neighbour length matches neither internal nor total face count",
            ));
        };
        let owner_note = parse_note_cells(owner_header.note.as_deref())?;
        let neighbour_note = parse_note_cells(neighbour_header.note.as_deref())?;
        if let (Some(a), Some(b)) = (owner_note, neighbour_note) {
            if a != b {
                return Err(bad("owner and neighbour nCells notes disagree"));
            }
        }
        let owner_bytes = &owner_map[owner_range.clone()];
        let neighbour_bytes = &neighbour_map[neighbour_range.clone()];
        let cell_count = owner_note.or(neighbour_note).unwrap_or_else(|| {
            (0..face_count)
                .map(|f| word_at(owner_bytes, f))
                .chain((0..internal_faces).map(|f| word_at(neighbour_bytes, f)))
                .max()
                .map_or(0, |m| m as usize + 1)
        });
        if cell_count > face_count + internal_faces {
            return Err(bad("declared cell count exceeds face endpoints"));
        }
        let mut seen = Bits::new(cell_count);
        let mut observed = 0usize;
        for f in 0..face_count {
            let own = word_at(owner_bytes, f) as usize;
            if own >= cell_count {
                return Err(bad(format!("face {f} owner {own} out of range")));
            }
            if !seen.insert(own) {
                observed += 1;
            }
            if f < internal_faces {
                let nei = word_at(neighbour_bytes, f) as usize;
                if nei >= cell_count || nei == own {
                    return Err(bad(format!("face {f} invalid neighbour {nei}")));
                }
                if !seen.insert(nei) {
                    observed += 1;
                }
            } else if padding == NeighbourPadding::PaddedNegOne
                && word_at(neighbour_bytes, f) != NONE
            {
                return Err(bad(format!(
                    "boundary face {f} neighbour padding is not -1"
                )));
            }
        }
        if observed != cell_count {
            return Err(bad("cell labels are not dense"));
        }
        Ok(Self {
            owner_map,
            owner_range,
            neighbour_map,
            neighbour_range,
            owner_header,
            neighbour_header,
            padding,
            internal_faces,
            face_count,
            cell_count,
        })
    }

    pub fn face_count(&self) -> usize {
        self.face_count
    }

    pub fn internal_faces(&self) -> usize {
        self.internal_faces
    }

    pub fn cell_count(&self) -> usize {
        self.cell_count
    }

    pub fn owner(&self, face: usize) -> u32 {
        word_at(&self.owner_map[self.owner_range.clone()], face)
    }

    pub fn neighbour(&self, face: usize) -> Option<u32> {
        (face < self.internal_faces)
            .then(|| word_at(&self.neighbour_map[self.neighbour_range.clone()], face))
    }

    pub fn owner_raw_bytes(&self) -> &[u8] {
        &self.owner_map
    }

    pub fn neighbour_raw_bytes(&self) -> &[u8] {
        &self.neighbour_map
    }

    pub fn owner_framing(&self) -> (&[u8], &[u8]) {
        (
            &self.owner_map[..self.owner_range.start],
            &self.owner_map[self.owner_range.end..],
        )
    }

    pub fn neighbour_framing(&self) -> (&[u8], &[u8]) {
        (
            &self.neighbour_map[..self.neighbour_range.start],
            &self.neighbour_map[self.neighbour_range.end..],
        )
    }

    pub fn build_cell_faces(&self) -> CellAdjacency {
        let mut counts = vec![0u32; self.cell_count];
        for f in 0..self.face_count {
            counts[self.owner(f) as usize] += 1;
            if let Some(nei) = self.neighbour(f) {
                counts[nei as usize] += 1;
            }
        }
        let mut offsets = Vec::with_capacity(self.cell_count + 1);
        let mut acc = 0u32;
        offsets.push(0);
        for c in &counts {
            acc += *c;
            offsets.push(acc);
        }
        let mut cursor = offsets[..self.cell_count].to_vec();
        let mut faces = vec![0u32; acc as usize];
        for f in 0..self.face_count {
            let own = self.owner(f) as usize;
            faces[cursor[own] as usize] = f as u32;
            cursor[own] += 1;
            if let Some(nei) = self.neighbour(f) {
                let n = nei as usize;
                faces[cursor[n] as usize] = f as u32;
                cursor[n] += 1;
            }
        }
        CellAdjacency { offsets, faces }
    }
}
