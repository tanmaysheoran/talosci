pub mod chunker;
pub(crate) mod durability;
pub mod hash;
mod immutable;
pub mod layout;
pub mod objects;
pub(crate) mod polymesh_delta;
pub mod store;
mod streams;

pub use chunker::{
    chunk_ranges, ChunkSlice, CDC_AVG_SIZE, CDC_MAX_SIZE, CDC_MIN_SIZE, SINGLE_CHUNK_THRESHOLD,
};
pub use durability::{replace_owned_file, StorageFailure, StoragePhase};
pub use hash::Hash;
pub(crate) use immutable::{ImmutableRoot, CONFIRM_BATCH};
pub use layout::{
    canon_f32, AuxStreamLayout, CellLayoutEntry, HeadRef, Layout, LayoutBody, NormalMeta,
    OrdStreamLayout, PolyMeshRole, PolyMeshStream, UgridByteOrder, UgridHeader, UgridPrecision,
    ENCODING_ADAPTIVE_STREAMS_V1, ENCODING_MESH_CELLS_V1, ENCODING_POLYMESH_DELTA_V1,
    ENCODING_RAW_CDC, ENCODING_UGRID_V1,
};
pub use objects::{serialize_canonical, FsObjectStore};
pub use store::{
    atomic_write, read_file_bytes, ChunkRef, ChunkSink, ChunkSource, FsChunkStore,
    InMemoryChunkStore,
};
pub use streams::StoredStream;
