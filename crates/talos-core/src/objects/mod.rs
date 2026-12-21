//! Typed Engineering Object Model per PLAN.md §1.3 & MESH_CODEC_PLAN.md §3.
//!
//! `Artifact` carries identity and semantic metadata only (no inline `chunks`),
//! so artifact IDs and derivation keys stay invariant across storage encodings.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cas::Hash;

macro_rules! define_artifact_kinds {
    ($(($variant:ident, $name:literal, $media:literal, $binary:literal)),* $(,)?) => {
        /// Built-in engineering artifact taxonomy (PLAN.md §1.3).
        ///
        /// A kind labels a file for reporting and merge policy. It does not imply that Talos
        /// can parse the format or has a dedicated codec for it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum ArtifactKind {
            $(#[serde(rename = $name)] $variant,)*
        }

        impl ArtifactKind {
            pub fn as_str(&self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            pub fn media_type(&self) -> &'static str {
                match self {
                    $(Self::$variant => $media,)*
                }
            }

            /// True if this artifact is non-mergeable binary geometry/mesh data (requires explicit conflict resolution).
            ///
            /// Text encodings such as IGES and glTF are included: their records refer to each
            /// other by index, so a textual or key-wise merge can silently corrupt geometry.
            pub fn is_binary_non_mergeable(&self) -> bool {
                match self {
                    $(Self::$variant => $binary,)*
                }
            }
        }
    };
}

define_artifact_kinds! {
    (CadStep, "cad.step", "model/step", true),
    (CadStl, "cad.stl", "model/stl", true),
    (CadObj, "cad.obj", "model/obj", true),
    (CadIges, "cad.iges", "model/iges", true),
    (CadSolidWorks, "cad.solidworks", "application/x-solidworks", true),
    (CadBlender, "cad.blender", "application/x-blender", true),
    (CadFbx, "cad.fbx", "application/x-fbx", true),
    (CadPly, "cad.ply", "application/x-ply", true),
    (CadGlb, "cad.glb", "model/gltf-binary", true),
    (CadGltf, "cad.gltf", "model/gltf+json", true),
    (MeshOpenFoam, "mesh.openfoam", "application/x-openfoam-mesh", true),
    (MeshVtk, "mesh.vtk", "application/x-vtk", true),
    (MeshUgrid, "mesh.ugrid", "application/x-ugrid", true),
    (MeshCgns, "mesh.cgns", "application/x-cgns", true),
    (MeshStarCcm, "mesh.starccm", "application/x-starccm", true),
    (MeshFluent, "mesh.fluent", "application/x-fluent", true),
    (MeshGmsh, "mesh.gmsh", "application/x-gmsh", true),
    (AeroMap, "aero.map", "application/json", false),
    (AeroPolar, "aero.polar", "application/json", false),
    (VehicleSetup, "vehicle.setup", "application/yaml", false),
    (TrackDefinition, "track.definition", "application/json", false),
    (SimLapTrace, "sim.lap_trace", "application/vnd.apache.parquet", true),
    (SimResiduals, "sim.residuals", "application/json", false),
    (ConfigPipeline, "config.pipeline", "application/yaml", false),
    (DocReport, "doc.report", "text/markdown", false),
    (GenericText, "generic.text", "text/plain", false),
    (GenericBinary, "generic.binary", "application/octet-stream", true),
}

impl ArtifactKind {
    /// True if this artifact is a structured text/config format eligible for 3-way merge & YAML/JSON diff.
    pub fn is_structured_config(&self) -> bool {
        matches!(
            self,
            Self::VehicleSetup
                | Self::ConfigPipeline
                | Self::AeroMap
                | Self::AeroPolar
                | Self::TrackDefinition
                | Self::SimResiduals
        )
    }

    /// Classify a workspace file by POSIX path, extension, and optional sample bytes.
    pub fn classify(rel_path: &str, sample: &[u8]) -> Self {
        let lower = rel_path.to_ascii_lowercase();
        let file_name = Path::new(&lower)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let ext = Path::new(&lower)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

        if file_name == "talos.yaml" || file_name == "talos.yml" {
            return Self::ConfigPipeline;
        }

        match ext {
            "step" | "stp" => Self::CadStep,
            "stl" => Self::CadStl,
            "obj" => Self::CadObj,
            "iges" | "igs" => Self::CadIges,
            "sldprt" | "sldasm" | "sldblk" | "slddrw" => Self::CadSolidWorks,
            "blend" => Self::CadBlender,
            "fbx" => Self::CadFbx,
            "ply" => Self::CadPly,
            "glb" => Self::CadGlb,
            "gltf" => Self::CadGltf,
            "vtk" | "vtu" | "vtp" | "vti" | "vtr" | "vts" | "vtm" | "pvtu" | "pvtp" | "pvti"
            | "pvtr" | "pvts" | "pvd" => Self::MeshVtk,
            "ugrid" => Self::MeshUgrid,
            "cgns" => Self::MeshCgns,
            "ccm" | "sim" => Self::MeshStarCcm,
            "cas" => Self::MeshFluent,
            "h5" if has_fluent_hdf5_suffix(file_name) => Self::MeshFluent,
            "msh" => {
                sniff_msh(sample).unwrap_or_else(|| Self::classify_unrecognized(&lower, sample))
            }
            "parquet" => Self::SimLapTrace,
            "md" | "html" | "pdf" => Self::DocReport,
            "yaml" | "yml" => {
                if lower.contains("vehicle")
                    || lower.contains("setup")
                    || lower.starts_with("params/")
                {
                    Self::VehicleSetup
                } else if lower.contains("track") || lower.contains("circuit") {
                    Self::TrackDefinition
                } else {
                    Self::GenericText
                }
            }
            "json" => {
                if lower.contains("aero_map") || lower.contains("aeromap") {
                    Self::AeroMap
                } else if lower.contains("polar") {
                    Self::AeroPolar
                } else if lower.contains("residual") {
                    Self::SimResiduals
                } else if lower.contains("track") || lower.contains("circuit") {
                    Self::TrackDefinition
                } else if lower.contains("setup") || lower.contains("vehicle") {
                    Self::VehicleSetup
                } else {
                    Self::GenericText
                }
            }
            "toml" | "txt" | "py" | "rs" | "ts" | "tsx" | "js" | "csv" | "sh" => Self::GenericText,
            _ => Self::classify_unrecognized(&lower, sample),
        }
    }

    fn classify_unrecognized(lower_path: &str, sample: &[u8]) -> Self {
        if lower_path.contains("polymesh") {
            Self::MeshOpenFoam
        } else if is_likely_text(sample) {
            Self::GenericText
        } else {
            Self::GenericBinary
        }
    }
}

/// Longest file prefix inspected when classifying by content.
const SNIFF_BYTES: usize = 8192;

fn has_fluent_hdf5_suffix(lower_file_name: &str) -> bool {
    [".cas.h5", ".msh.h5"].iter().any(|suffix| {
        lower_file_name
            .strip_suffix(suffix)
            .is_some_and(|stem| !stem.is_empty())
    })
}

/// Identify a `.msh` file from its first token, or return `None` if it is neither
/// Gmsh (`$MeshFormat`) nor a Fluent legacy mesh (`(index ...)` sections).
fn sniff_msh(sample: &[u8]) -> Option<ArtifactKind> {
    let head = sample[..sample.len().min(SNIFF_BYTES)].trim_ascii_start();
    if let Some(rest) = head.strip_prefix(b"$MeshFormat") {
        return rest
            .first()
            .is_some_and(u8::is_ascii_whitespace)
            .then_some(ArtifactKind::MeshGmsh);
    }

    let section = head.strip_prefix(b"(")?.trim_ascii_start();
    let digits = section.iter().take_while(|b| b.is_ascii_digit()).count();
    let (index, body) = section.split_at(digits);
    let body = body.trim_ascii_start();
    let is_fluent = match index {
        b"0" | b"1" => body.starts_with(b"\""),
        b"2" => matches!(body, [b'2' | b'3', b')', ..]),
        b"10" | b"12" | b"13" | b"39" | b"45" => body.starts_with(b"("),
        _ => false,
    };
    is_fluent.then_some(ArtifactKind::MeshFluent)
}

fn is_likely_text(sample: &[u8]) -> bool {
    let check = &sample[..sample.len().min(SNIFF_BYTES)];
    if check.contains(&0) {
        return false;
    }
    std::str::from_utf8(check).is_ok()
}

/// Hydration policy for a `TreeEntry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hydration {
    Eager,
    Lazy,
}

impl Hydration {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Eager => "eager",
            Self::Lazy => "lazy",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "lazy" => Self::Lazy,
            _ => Self::Eager,
        }
    }
}

/// Tracked artifact identity + extracted semantic metadata (storage layout lives in `Layout`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    #[serde(rename = "type")]
    pub obj_type: String,
    pub schema_version: u32,
    pub kind: ArtifactKind,
    pub media_type: String,
    pub size_bytes: u64,
    pub content_hash: Hash,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_meta: Option<serde_json::Value>,
}

impl Artifact {
    pub fn new(
        kind: ArtifactKind,
        size_bytes: u64,
        content_hash: Hash,
        semantic_meta: Option<serde_json::Value>,
    ) -> Self {
        Self {
            obj_type: "artifact".to_string(),
            schema_version: 1,
            kind,
            media_type: kind.media_type().to_string(),
            size_bytes,
            content_hash,
            semantic_meta,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeEntry {
    pub path: String,
    pub artifact_id: Hash,
    pub mode: String,
    pub hydration: Hydration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree {
    #[serde(rename = "type")]
    pub obj_type: String,
    pub entries: Vec<TreeEntry>,
}

impl Tree {
    pub fn new(mut entries: Vec<TreeEntry>) -> Self {
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Self {
            obj_type: "tree".to_string(),
            entries,
        }
    }

    pub fn entry_map(&self) -> BTreeMap<&str, &TreeEntry> {
        self.entries.iter().map(|e| (e.path.as_str(), e)).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorType {
    Human,
    Ci,
    Agent,
}

impl ActorType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Ci => "ci",
            Self::Agent => "agent",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    #[serde(rename = "type")]
    pub actor_type: ActorType,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolverRef {
    pub name: String,
    pub version: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ComputeStats {
    pub wall_seconds: f64,
    pub cpu_core_hours: f64,
    pub peak_ram_mb: u64,
    pub mesh_cells: u64,
    pub atr_units: f64,
}

/// Immutable provenance receipt tying inputs + solver + params -> outputs + metrics + compute cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Derivation {
    #[serde(rename = "type")]
    pub obj_type: String,
    pub derivation_key: Hash,
    pub stage: String,
    pub profile: String,
    pub inputs: BTreeMap<String, Hash>,
    pub params: serde_json::Value,
    pub solver: SolverRef,
    pub outputs: BTreeMap<String, Hash>,
    pub metrics: serde_json::Value,
    pub compute: ComputeStats,
    pub actor: Actor,
    pub created_at: String,
}

impl Derivation {
    /// Deterministic BLAKE3 derivation key for O(1) stage cache lookup.
    pub fn compute_key(
        stage: &str,
        inputs: &BTreeMap<String, Hash>,
        params: &serde_json::Value,
        solver_digest: &str,
    ) -> Hash {
        let canonical = serde_json::json!({
            "stage": stage,
            "inputs": inputs,
            "params": canonicalize_json(params),
            "solver_digest": solver_digest,
        });
        let bytes = serde_json::to_vec(&canonical).expect("canonical json serialization");
        Hash::derive_key("talosci derivation-key v1", &bytes)
    }
}

/// Recursively sort JSON object keys for deterministic hashing.
pub fn canonicalize_json(val: &serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::Object(map) => {
            let mut sorted: BTreeMap<String, serde_json::Value> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(canonicalize_json).collect())
        }
        other => other.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GateSummary {
    pub passed: u32,
    pub warned: u32,
    pub failed: u32,
}

impl GateSummary {
    pub fn status_label(&self) -> &'static str {
        if self.failed > 0 {
            "fail"
        } else if self.warned > 0 {
            "warn"
        } else {
            "pass"
        }
    }
}

/// Immutable commit node in the Talos VCS DAG.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(rename = "type")]
    pub obj_type: String,
    pub parents: Vec<Hash>,
    pub tree_id: Hash,
    pub derivations: Vec<Hash>,
    pub gate_summary: GateSummary,
    pub author: String,
    pub actor_type: ActorType,
    pub timestamp: String,
    pub message: String,
    pub tags: Vec<String>,
}

/// Advisory/exclusive binary file lock record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockRecord {
    pub path: String,
    pub owner: String,
    pub branch: String,
    pub reason: String,
    pub acquired_at: String,
}

/// Recorded unresolved binary/text merge conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub path: String,
    pub base_artifact_id: Option<Hash>,
    pub ours_artifact_id: Option<Hash>,
    pub theirs_artifact_id: Option<Hash>,
    pub kind: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_kind_classification() {
        assert_eq!(
            ArtifactKind::classify("cad/rear_wing.stl", &[]),
            ArtifactKind::CadStl
        );
        assert_eq!(
            ArtifactKind::classify("cad/FRONT_WING.STEP", &[]),
            ArtifactKind::CadStep
        );
        assert_eq!(
            ArtifactKind::classify("params/vehicle.yaml", b"mass: 200"),
            ArtifactKind::VehicleSetup
        );
        assert_eq!(
            ArtifactKind::classify("talos.yaml", b"version: 1"),
            ArtifactKind::ConfigPipeline
        );
        assert_eq!(
            ArtifactKind::classify("build/aero_map.json", b"{}"),
            ArtifactKind::AeroMap
        );
        assert_eq!(
            ArtifactKind::classify("runs/cfd/field.vtk", &[0, 1, 2]),
            ArtifactKind::MeshVtk
        );
    }

    #[test]
    fn derivation_key_is_order_invariant_for_json_params() {
        let mut inputs = BTreeMap::new();
        inputs.insert("geometry".to_string(), Hash::of_bytes(b"wing"));
        let p1 = serde_json::json!({"b": 2, "a": 1});
        let p2 = serde_json::json!({"a": 1, "b": 2});
        let k1 = Derivation::compute_key("aero", &inputs, &p1, "sha256:abc");
        let k2 = Derivation::compute_key("aero", &inputs, &p2, "sha256:abc");
        assert_eq!(k1, k2);
    }
}
