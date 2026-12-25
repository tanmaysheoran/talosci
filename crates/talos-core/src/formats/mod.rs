//! Bounded, read-only recognition and metadata for engineering files.
//!
//! A file name only suggests a reader. Confirmation needs structure found in the bytes or a
//! documented project role. Readers never run scripts, start vendor software or open files
//! outside the inspected snapshot, and they do not change stored artifact kinds or layouts.

mod ansys;
mod cad;
mod cfd;
pub(crate) mod container;
pub(crate) mod input;
pub mod maya_scene;
mod metadata;
mod native;
pub(crate) use native::solidworks_blocks;
mod probe;
mod references;
mod registry;
mod report;
mod snapshot;

pub(crate) use container::inflate::{inflate_raw, inflate_zlib};
pub use input::Limits;
pub use metadata::*;
pub(crate) use native::solidworks::{block_payloads, has_block_marker};
pub use references::{EntryKind, Reference, ReferenceState, SnapshotFiles};
pub use registry::{
    formats, inspect_bytes, inspect_name, name_candidates, FormatDescriptor, Source,
};
pub use report::{
    Confidence, InspectionReport, ReaderInfo, Status, Units, View, Warning, WarningCode,
    INSPECTION_SCHEMA,
};
pub use snapshot::SnapshotSource;
