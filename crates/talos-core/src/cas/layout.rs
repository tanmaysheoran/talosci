//! Storage `Layout` objects, independent of artifact identity.
//!
//! Splitting `Layout` out of `Artifact` keeps `artifact_id` and `derivation_key`
//! completely independent of how raw bytes are stored or re-encoded.

use serde::{Deserialize, Serialize};

use crate::cas::hash::Hash;
use crate::cas::store::ChunkRef;
use crate::cas::streams::StoredStream;
use crate::error::{Result, TalosError};

pub const ENCODING_RAW_CDC: &str = "raw-cdc";
pub const ENCODING_MESH_CELLS_V1: &str = "mesh-cells-v1";
pub const ENCODING_POLYMESH_DELTA_V1: &str = "polymesh-delta-v1";
pub const ENCODING_UGRID_V1: &str = "ugrid-v1";
pub const ENCODING_ADAPTIVE_STREAMS_V1: &str = "adaptive-streams-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UgridByteOrder {
    Big,
    Little,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UgridPrecision {
    F32,
    F64,
}

/// Binary AFLR3 variant and its seven header counts, in file order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UgridHeader {
    pub byte_order: UgridByteOrder,
    pub precision: UgridPrecision,
    pub points: u32,
    pub triangles: u32,
    pub quads: u32,
    pub tetrahedra: u32,
    pub pyramids: u32,
    pub prisms: u32,
    pub hexahedra: u32,
}

/// Fixed roles; serialized metadata never supplies filesystem paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolyMeshRole {
    Points,
    Faces,
    Owner,
    Neighbour,
}

impl PolyMeshRole {
    pub(crate) const OUTPUTS: [Self; 4] = [Self::Points, Self::Faces, Self::Owner, Self::Neighbour];
    pub(crate) const BASE_NAMES: [&'static str; 5] =
        ["points", "faces", "owner", "neighbour", "boundary"];

    /// Whether `path` names a mesh file that deltas may later read as an ordinary raw stream.
    pub(crate) fn is_base_path(path: &str) -> bool {
        path.rsplit_once('/').is_some_and(|(dir, name)| {
            (dir == "polyMesh" || dir.ends_with("/polyMesh")) && Self::BASE_NAMES.contains(&name)
        })
    }

    pub(crate) fn file_name(self) -> &'static str {
        match self {
            Self::Points => "points",
            Self::Faces => "faces",
            Self::Owner => "owner",
            Self::Neighbour => "neighbour",
        }
    }

    fn base_count(self) -> usize {
        if self == Self::Points {
            1
        } else {
            Self::BASE_NAMES.len()
        }
    }
}

/// Streams partition the flat chunk list sequentially; each stream starts at offset zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolyMeshStream {
    pub chunk_count: u32,
    pub size: u64,
    pub hash: Hash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadRef {
    pub hash: Hash,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalMeta {
    pub predictor: u8,
}

/// Per-cell layout entry in `mesh-cells-v1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellLayoutEntry {
    pub geom: Hash,
    pub geom_size: u64,
    pub tri_count: u32,
    pub vert_count: u32,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AuxStreamLayout {
    Trivial,
    Stream { size: u64, chunks: Vec<ChunkRef> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum OrdStreamLayout {
    Identity,
    Stream { size: u64, chunks: Vec<ChunkRef> },
}

/// Storage layout object keyed by `content_hash`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "encoding")]
pub enum LayoutBody {
    #[serde(rename = "raw-cdc")]
    RawCdc { chunks: Vec<ChunkRef> },

    #[serde(rename = "mesh-cells-v1")]
    MeshCellsV1 {
        frontend: String,
        geom_hash: Hash,
        triangle_count: u32,
        head: HeadRef,
        normals: NormalMeta,
        cells: Vec<CellLayoutEntry>,
        aux: AuxStreamLayout,
        ord: OrdStreamLayout,
    },

    #[serde(rename = "polymesh-delta-v1")]
    PolyMeshDeltaV1 {
        role: PolyMeshRole,
        /// Raw streams in fixed role order: only points, or all five base files.
        base: Vec<PolyMeshStream>,
        patch: PolyMeshStream,
        chunks: Vec<ChunkRef>,
    },

    #[serde(rename = "ugrid-v1")]
    UgridV1 {
        grid: UgridHeader,
        /// One transformed block per chunk; offsets exclude the 28-byte file header.
        chunks: Vec<ChunkRef>,
    },

    #[serde(rename = "adaptive-streams-v1")]
    AdaptiveStreamsV1 {
        /// Instructions that rebuild the file from the other two streams.
        recipe: StoredStream,
        /// Container headers and other short gaps.
        framing: StoredStream,
        /// File contents, unpacked and rearranged where that saves space.
        content: StoredStream,
        chunks: Vec<ChunkRef>,
    },
}

/// Partitioned streams of a validated `polymesh-delta-v1` layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PartitionedPolyMeshV1 {
    pub role: PolyMeshRole,
    pub bases: Vec<(PolyMeshStream, Vec<ChunkRef>)>,
    pub patch: (PolyMeshStream, Vec<ChunkRef>),
}

/// Top-level canonical JSON `Layout` object stored in `.talos/store/objects/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(rename = "type")]
    pub obj_type: String,
    pub schema_version: u32,
    pub content_hash: Hash,
    pub size_bytes: u64,
    #[serde(flatten)]
    pub body: LayoutBody,
}

impl Layout {
    pub fn raw_cdc(content_hash: Hash, size_bytes: u64, chunks: Vec<ChunkRef>) -> Self {
        Self {
            obj_type: "layout".to_string(),
            schema_version: 1,
            content_hash,
            size_bytes,
            body: LayoutBody::RawCdc { chunks },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mesh_cells_v1(
        content_hash: Hash,
        size_bytes: u64,
        frontend: String,
        geom_hash: Hash,
        triangle_count: u32,
        head: HeadRef,
        normals: NormalMeta,
        cells: Vec<CellLayoutEntry>,
        aux: AuxStreamLayout,
        ord: OrdStreamLayout,
    ) -> Self {
        Self {
            obj_type: "layout".to_string(),
            schema_version: 1,
            content_hash,
            size_bytes,
            body: LayoutBody::MeshCellsV1 {
                frontend,
                geom_hash,
                triangle_count,
                head,
                normals,
                cells,
                aux,
                ord,
            },
        }
    }

    pub fn encoding_name(&self) -> &'static str {
        match &self.body {
            LayoutBody::RawCdc { .. } => ENCODING_RAW_CDC,
            LayoutBody::MeshCellsV1 { .. } => ENCODING_MESH_CELLS_V1,
            LayoutBody::PolyMeshDeltaV1 { .. } => ENCODING_POLYMESH_DELTA_V1,
            LayoutBody::UgridV1 { .. } => ENCODING_UGRID_V1,
            LayoutBody::AdaptiveStreamsV1 { .. } => ENCODING_ADAPTIVE_STREAMS_V1,
        }
    }

    pub(crate) fn ugrid_v1(
        content_hash: Hash,
        size_bytes: u64,
        grid: UgridHeader,
        chunks: Vec<ChunkRef>,
    ) -> Self {
        Self {
            obj_type: "layout".into(),
            schema_version: 1,
            content_hash,
            size_bytes,
            body: LayoutBody::UgridV1 { grid, chunks },
        }
    }

    /// Check encoding-specific metadata before any of it is trusted.
    pub(crate) fn validate(&self) -> Result<()> {
        if self.obj_type != "layout" || self.schema_version != 1 {
            return Err(TalosError::MeshCodec("invalid layout header".into()));
        }
        match &self.body {
            LayoutBody::RawCdc { chunks } => validate_raw_cdc_chunks(self.size_bytes, chunks),
            LayoutBody::UgridV1 { .. } => crate::mesh::ugrid::validate(self).map(|_| ()),
            LayoutBody::PolyMeshDeltaV1 { .. } => self.validate_polymesh_delta(),
            LayoutBody::AdaptiveStreamsV1 { .. } => self.split_adaptive_streams().map(|_| ()),
            LayoutBody::MeshCellsV1 { .. } => Ok(()),
        }
    }

    pub(crate) fn validate_raw_cdc_stream(&self) -> Result<&[ChunkRef]> {
        if self.obj_type != "layout" || self.schema_version != 1 {
            return Err(TalosError::MeshCodec("invalid raw layout header".into()));
        }
        let LayoutBody::RawCdc { chunks } = &self.body else {
            return Err(TalosError::MeshCodec("expected a raw-cdc layout".into()));
        };
        validate_polymesh_chunks(self.size_bytes, chunks)?;
        Ok(chunks)
    }

    pub(crate) fn polymesh_delta_v1(
        content_hash: Hash,
        size_bytes: u64,
        role: PolyMeshRole,
        base: Vec<PolyMeshStream>,
        patch: PolyMeshStream,
        chunks: Vec<ChunkRef>,
    ) -> Self {
        Self {
            obj_type: "layout".into(),
            schema_version: 1,
            content_hash,
            size_bytes,
            body: LayoutBody::PolyMeshDeltaV1 {
                role,
                base,
                patch,
                chunks,
            },
        }
    }

    pub(crate) fn split_polymesh_v1(&self) -> Result<PartitionedPolyMeshV1> {
        let LayoutBody::PolyMeshDeltaV1 {
            role,
            base,
            patch,
            chunks,
        } = &self.body
        else {
            return Err(TalosError::MeshCodec(
                "expected a polyMesh delta layout".into(),
            ));
        };
        if self.obj_type != "layout"
            || self.schema_version != 1
            || self.size_bytes == 0
            || base.len() != role.base_count()
        {
            return Err(TalosError::MeshCodec(
                "invalid polyMesh delta layout header".into(),
            ));
        }
        let mut remaining = chunks.as_slice();
        let mut bases = Vec::with_capacity(base.len());
        for stream in base {
            let count = stream.chunk_count as usize;
            if count == 0 || count > remaining.len() {
                return Err(TalosError::MeshCodec(
                    "invalid polyMesh delta chunk count".into(),
                ));
            }
            let (refs, tail) = remaining.split_at(count);
            validate_polymesh_chunks(stream.size, refs)?;
            bases.push((stream.clone(), refs.to_vec()));
            remaining = tail;
        }
        let patch_count = patch.chunk_count as usize;
        if patch_count == 0 || patch_count != remaining.len() {
            return Err(TalosError::MeshCodec(
                "invalid or unassigned polyMesh delta chunks".into(),
            ));
        }
        validate_polymesh_chunks(patch.size, remaining)?;
        Ok(PartitionedPolyMeshV1 {
            role: *role,
            bases,
            patch: (patch.clone(), remaining.to_vec()),
        })
    }

    pub(crate) fn validate_polymesh_delta(&self) -> Result<()> {
        if !matches!(self.body, LayoutBody::PolyMeshDeltaV1 { .. }) {
            return Ok(());
        }
        self.split_polymesh_v1().map(|_| ())
    }

    /// Return every chunk hash referenced by this layout (used by `talos gc` and remote sync).
    pub fn referenced_chunks(&self) -> Vec<Hash> {
        let mut hashes = Vec::new();
        match &self.body {
            LayoutBody::RawCdc { chunks }
            | LayoutBody::PolyMeshDeltaV1 { chunks, .. }
            | LayoutBody::UgridV1 { chunks, .. }
            | LayoutBody::AdaptiveStreamsV1 { chunks, .. } => {
                hashes.extend(chunks.iter().map(|c| c.hash));
            }
            LayoutBody::MeshCellsV1 {
                head,
                cells,
                aux,
                ord,
                ..
            } => {
                hashes.push(head.hash);
                hashes.extend(cells.iter().map(|c| c.geom));
                if let AuxStreamLayout::Stream { chunks, .. } = aux {
                    hashes.extend(chunks.iter().map(|c| c.hash));
                }
                if let OrdStreamLayout::Stream { chunks, .. } = ord {
                    hashes.extend(chunks.iter().map(|c| c.hash));
                }
            }
        }
        hashes
    }
}

pub(crate) fn validate_raw_cdc_chunks(size: u64, chunks: &[ChunkRef]) -> Result<()> {
    if size == 0 {
        if !chunks.is_empty() {
            return Err(TalosError::MeshCodec(
                "empty raw-cdc layout cannot reference chunks".into(),
            ));
        }
        return Ok(());
    }
    let mut offset = 0u64;
    for chunk in chunks {
        if chunk.offset != offset || chunk.size == 0 {
            return Err(TalosError::MeshCodec("invalid raw-cdc chunk range".into()));
        }
        offset = offset
            .checked_add(chunk.size)
            .ok_or_else(|| TalosError::MeshCodec("raw-cdc chunk range overflow".into()))?;
    }
    if offset != size {
        return Err(TalosError::MeshCodec("invalid raw-cdc stream size".into()));
    }
    Ok(())
}

pub(crate) fn validate_polymesh_chunks(size: u64, chunks: &[ChunkRef]) -> Result<()> {
    let mut offset = 0u64;
    for chunk in chunks {
        if chunk.offset != offset || chunk.size == 0 || chunk.size > u64::from(super::CDC_MAX_SIZE)
        {
            return Err(TalosError::MeshCodec(
                "invalid polyMesh delta chunk range".into(),
            ));
        }
        offset = offset
            .checked_add(chunk.size)
            .ok_or_else(|| TalosError::MeshCodec("polyMesh delta chunk range overflow".into()))?;
    }
    if offset != size || size == 0 {
        return Err(TalosError::MeshCodec(
            "invalid polyMesh delta stream size".into(),
        ));
    }
    Ok(())
}

/// Normalize `-0.0` to `+0.0` for deterministic JSON float formatting.
#[inline]
pub fn canon_f32(v: f32) -> f32 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_raw_cdc_and_mesh_json_roundtrip() {
        let ch = Hash::of_bytes(b"file");
        let c1 = Hash::of_bytes(b"chunk1");
        let raw = Layout::raw_cdc(
            ch,
            100,
            vec![ChunkRef {
                hash: c1,
                offset: 0,
                size: 100,
            }],
        );
        let j = serde_json::to_string(&raw).unwrap();
        let parsed: Layout = serde_json::from_str(&j).unwrap();
        assert_eq!(parsed, raw);
        assert_eq!(parsed.referenced_chunks(), vec![c1]);

        let gh = Hash::of_bytes(b"geom");
        let hh = Hash::of_bytes(b"head");
        let mesh = Layout::mesh_cells_v1(
            ch,
            5084,
            "stl-binary".to_string(),
            gh,
            100,
            HeadRef { hash: hh, size: 84 },
            NormalMeta { predictor: 1 },
            vec![CellLayoutEntry {
                geom: c1,
                geom_size: 800,
                tri_count: 100,
                vert_count: 52,
                bbox_min: [0.0, 0.0, 0.0],
                bbox_max: [1.0, 1.0, 1.0],
            }],
            AuxStreamLayout::Trivial,
            OrdStreamLayout::Identity,
        );
        let mj = serde_json::to_string(&mesh).unwrap();
        let mparsed: Layout = serde_json::from_str(&mj).unwrap();
        assert_eq!(mparsed, mesh);
        assert_eq!(mparsed.referenced_chunks(), vec![hh, c1]);
    }
}
