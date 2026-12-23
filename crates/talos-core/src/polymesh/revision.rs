//! Canonical inventory, grouping, capability, and source attribution value types for OpenFOAM polyMesh revisions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cas::{serialize_canonical, Hash};
use crate::error::Result;

/// Canonical role of a file inside an OpenFOAM `polyMesh` directory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshMemberRole {
    Points,
    Faces,
    Owner,
    Neighbour,
    Boundary,
    CellZones,
    FaceZones,
    PointZones,
    Set,
    Addressing,
    Ancillary,
}

impl MeshMemberRole {
    /// Classify a path relative to its owning `polyMesh` directory.
    pub fn classify(member_rel: &str) -> Self {
        match member_rel {
            "points" => Self::Points,
            "faces" => Self::Faces,
            "owner" => Self::Owner,
            "neighbour" => Self::Neighbour,
            "boundary" => Self::Boundary,
            "cellZones" => Self::CellZones,
            "faceZones" => Self::FaceZones,
            "pointZones" => Self::PointZones,
            other if other.starts_with("sets/") => Self::Set,
            other
                if other.ends_with("Addressing")
                    || other.ends_with("ProcAddressing")
                    || other == "meshModifiers" =>
            {
                Self::Addressing
            }
            _ => Self::Ancillary,
        }
    }

    /// Return whether this member is one of the five core OpenFOAM mesh files.
    pub fn is_core(&self) -> bool {
        matches!(
            self,
            Self::Points | Self::Faces | Self::Owner | Self::Neighbour | Self::Boundary
        )
    }

    /// Return whether this member stores entity labels that must be remapped when topology changes.
    pub fn carries_addressing(&self) -> bool {
        matches!(
            self,
            Self::CellZones | Self::FaceZones | Self::PointZones | Self::Set | Self::Addressing
        )
    }
}

/// One immutable member entry inside a logical `polyMesh` revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshMember {
    pub relative_path: String,
    pub member_path: String,
    pub artifact_id: Hash,
    pub content_hash: Hash,
    pub size: u64,
    pub mode: String,
    pub role: MeshMemberRole,
}

/// Stable logical identity for a `polyMesh` directory within a repository tree.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MeshGroupKey {
    pub case_root: String,
    pub region: Option<String>,
    pub instance: String,
    pub partition: Option<u32>,
    pub dir_path: String,
}

impl MeshGroupKey {
    /// Parse a normalized repository-relative `polyMesh` directory path into its structured key.
    pub fn from_dir(dir_path: &str) -> Option<Self> {
        let trimmed = dir_path.trim_matches('/');
        let parts: Vec<&str> = trimmed.split('/').collect();
        if *parts.last()? != "polyMesh" {
            return None;
        }
        let prefix = &parts[..parts.len() - 1];
        if prefix.is_empty() {
            return Some(Self {
                case_root: String::new(),
                region: None,
                instance: "constant".into(),
                partition: None,
                dir_path: trimmed.into(),
            });
        }
        let mut idx = prefix.len();
        let mut region = None;
        let mut instance = "constant".to_string();
        if idx >= 1 && is_mesh_instance(prefix[idx - 1]) {
            instance = prefix[idx - 1].to_string();
            idx -= 1;
        } else if idx >= 2 && is_mesh_instance(prefix[idx - 2]) {
            region = Some(prefix[idx - 1].to_string());
            instance = prefix[idx - 2].to_string();
            idx -= 2;
        }
        let mut partition = None;
        if idx >= 1 {
            if let Some(rest) = prefix[idx - 1].strip_prefix("processor") {
                if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(proc_id) = rest.parse::<u32>() {
                        partition = Some(proc_id);
                        idx -= 1;
                    }
                }
            }
        }
        let case_root = prefix[..idx].join("/");
        Some(Self {
            case_root,
            region,
            instance,
            partition,
            dir_path: trimmed.into(),
        })
    }

    /// Return the stable canonical string key for database indexing and reporting.
    pub fn canonical_key(&self) -> &str {
        &self.dir_path
    }
}

fn is_mesh_instance(component: &str) -> bool {
    component == "constant" || is_numeric_time(component)
}

/// Return whether a path component represents an OpenFOAM numeric time directory.
pub fn is_numeric_time(component: &str) -> bool {
    !component.is_empty()
        && component
            .parse::<f64>()
            .is_ok_and(|value| value.is_finite())
        && component.bytes().any(|b| b.is_ascii_digit())
}

/// Split a repository-relative path at the exact `polyMesh` component, if present.
pub fn discover_group_dir(rel_path: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = rel_path.split('/').collect();
    let pos = parts.iter().position(|part| *part == "polyMesh")?;
    if pos + 1 >= parts.len() {
        return None;
    }
    let dir_path = parts[..=pos].join("/");
    let member_rel = parts[pos + 1..].join("/");
    Some((dir_path, member_rel))
}

/// How the mesh is managed relative to repository inputs and provenance receipts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshOrigin {
    Direct,
    Generated,
    Hybrid,
    Unknown,
}

/// How a mesh changed relative to its comparison base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshChangeKind {
    Identical,
    MetadataOnly,
    PointMotion,
    Permutation,
    LocalTopology,
    GlobalRemesh,
    Unsupported,
    Ambiguous,
}

/// Explicit provenance evidence attached to a logical mesh revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationEvidence {
    pub origin: MeshOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_digest: Option<Hash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derivation_id: Option<Hash>,
    #[serde(default)]
    pub input_inventory: BTreeMap<String, Hash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_declaration: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Default for GenerationEvidence {
    fn default() -> Self {
        Self {
            origin: MeshOrigin::Unknown,
            recipe_digest: None,
            derivation_id: None,
            input_inventory: BTreeMap::new(),
            tool_identity: None,
            policy_declaration: None,
            notes: Vec::new(),
        }
    }
}

/// Complete representation-independent inventory of one `polyMesh` group in one tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshRevision {
    pub group_key: MeshGroupKey,
    pub inventory: Vec<MeshMember>,
    pub revision_digest: Hash,
    pub generation_evidence: GenerationEvidence,
}

#[derive(Serialize)]
struct CanonicalDigestMember<'a> {
    member_path: &'a str,
    role: &'a MeshMemberRole,
    content_hash: Hash,
    size: u64,
    mode: &'a str,
}

#[derive(Serialize)]
struct CanonicalRevisionDigest<'a> {
    domain: &'static str,
    version: u32,
    members: Vec<CanonicalDigestMember<'a>>,
}

impl MeshRevision {
    /// Construct a `MeshRevision` and compute its canonical encoding-independent digest.
    pub fn from_members(
        group_key: MeshGroupKey,
        mut inventory: Vec<MeshMember>,
        generation_evidence: GenerationEvidence,
    ) -> Result<Self> {
        inventory.sort_by(|a, b| a.member_path.cmp(&b.member_path));
        let payload = CanonicalRevisionDigest {
            domain: "talos-polymesh-revision",
            version: 1,
            members: inventory
                .iter()
                .map(|m| CanonicalDigestMember {
                    member_path: &m.member_path,
                    role: &m.role,
                    content_hash: m.content_hash,
                    size: m.size,
                    mode: &m.mode,
                })
                .collect(),
        };
        let (revision_digest, _) = serialize_canonical(&payload)?;
        Ok(Self {
            group_key,
            inventory,
            revision_digest,
            generation_evidence,
        })
    }

    /// Look up a member by its path relative to the `polyMesh` directory.
    pub fn member(&self, member_path: &str) -> Option<&MeshMember> {
        self.inventory.iter().find(|m| m.member_path == member_path)
    }

    /// Return whether all five core files are present.
    pub fn has_core_members(&self) -> bool {
        ["points", "faces", "owner", "neighbour", "boundary"]
            .iter()
            .all(|name| self.member(name).is_some())
    }
}

/// Availability status for an independent mesh reader or writer capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CapabilityStatus {
    Available,
    Unavailable { reason: String },
}

impl CapabilityStatus {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

/// Independent capability vector reported for a read mesh revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshCapabilities {
    pub restore_bytes: CapabilityStatus,
    pub inspect_topology: CapabilityStatus,
    pub prove_stable_labels: CapabilityStatus,
    pub write_point_motion: CapabilityStatus,
    pub remap_addressing: CapabilityStatus,
    pub validate_geometry: CapabilityStatus,
    pub run_recipe: CapabilityStatus,
}

/// Structured distinction between absent, deferred, unsupported, and failing inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStatus {
    Absent,
    Deferred,
    Unsupported,
    Ambiguous,
    Invalid,
    Corrupt,
    ResourceLimit,
}

/// Authoritative provenance for a single composed entity record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceAttribution {
    Base,
    Ours,
    Theirs,
    Agreed,
    Resolved,
    InsertedOurs,
    InsertedTheirs,
}

/// Summary counts of entity-level edits in a three-way comparison.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditCounts {
    pub ours_only: usize,
    pub theirs_only: usize,
    pub identical: usize,
    pub divergent: usize,
    pub unchanged: usize,
}

impl EditCounts {
    pub fn ours_changed(&self) -> usize {
        self.ours_only + self.identical + self.divergent
    }

    pub fn theirs_changed(&self) -> usize {
        self.theirs_only + self.identical + self.divergent
    }

    pub fn unique_changed(&self) -> usize {
        self.ours_only + self.theirs_only + self.identical + self.divergent
    }
}
