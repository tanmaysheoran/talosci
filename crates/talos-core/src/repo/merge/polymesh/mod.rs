//! OpenFOAM polyMesh group discovery, provenance, policy, candidate lifecycle, resolution, and guarded publication.

pub mod adoption;
pub mod candidate;
pub mod groups;
mod guards;
pub mod orchestrate;
pub mod plan;
pub mod plan_coords;
pub mod policy;
pub mod preview;
pub mod provenance;
pub mod publication;
pub mod resolution;

pub use candidate::{
    CandidateDescriptor, CandidateOutputEntry, ExportedMeshInputs, MergeReportV2, MeshGroupSummary,
    MeshMergeReport, MeshPreviewPayload, MeshRegionsPage,
};
pub use policy::MeshOutcome;
