//! Repository policy configuration for OpenFOAM `polyMesh` merging and provenance declarations.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cas::{serialize_canonical, Hash};
use crate::error::{Result, TalosError};

fn default_true() -> bool {
    true
}

fn default_auto_merge() -> String {
    "independent".into()
}

fn default_overlapping_regions() -> String {
    "review".into()
}

fn default_unknown_origin() -> String {
    "review".into()
}

/// Trusted project declaration for a generated OpenFOAM mesh case.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshRecipePolicy {
    pub profile: String,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

/// Policy knobs under `[merge.mesh]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeMeshSection {
    #[serde(default = "default_auto_merge")]
    pub auto_merge: String,
    #[serde(default = "default_overlapping_regions")]
    pub overlapping_regions: String,
    #[serde(default = "default_true")]
    pub require_validation: bool,
    #[serde(default)]
    pub allow_local_remesh: bool,
    #[serde(default)]
    pub allow_permutation: bool,
    #[serde(default)]
    pub require_check_mesh: bool,
    #[serde(default = "default_unknown_origin")]
    pub unknown_origin: String,
    #[serde(default)]
    pub authoritative_paths: Vec<String>,
    #[serde(default)]
    pub generation_recipes: BTreeMap<String, MeshRecipePolicy>,
}

impl Default for MergeMeshSection {
    fn default() -> Self {
        Self {
            auto_merge: default_auto_merge(),
            overlapping_regions: default_overlapping_regions(),
            require_validation: true,
            allow_local_remesh: false,
            allow_permutation: false,
            require_check_mesh: false,
            unknown_origin: default_unknown_origin(),
            authoritative_paths: Vec::new(),
            generation_recipes: BTreeMap::new(),
        }
    }
}

/// Top-level `[merge]` repository configuration section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeSection {
    #[serde(default)]
    pub mesh: MergeMeshSection,
}

impl MergeSection {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl MergeMeshSection {
    /// Validate enum values and mandatory safety invariants.
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.auto_merge.as_str(), "off" | "review" | "independent") {
            return Err(TalosError::InvalidOperation(format!(
                "merge.mesh.auto_merge must be off, review, or independent (got '{}')",
                self.auto_merge
            )));
        }
        if !matches!(self.overlapping_regions.as_str(), "review" | "validated") {
            return Err(TalosError::InvalidOperation(format!(
                "merge.mesh.overlapping_regions must be review or validated (got '{}')",
                self.overlapping_regions
            )));
        }
        if !self.require_validation {
            return Err(TalosError::InvalidOperation(
                "merge.mesh.require_validation cannot be disabled for mesh merging".into(),
            ));
        }
        if !matches!(self.unknown_origin.as_str(), "review" | "block") {
            return Err(TalosError::InvalidOperation(format!(
                "merge.mesh.unknown_origin must be review or block (got '{}')",
                self.unknown_origin
            )));
        }
        Ok(())
    }

    /// Compute the canonical digest binding candidate approvals to effective merge policy.
    pub fn policy_digest(&self) -> Result<Hash> {
        let (digest, _) = serialize_canonical(self)?;
        Ok(digest)
    }

    pub(crate) fn get_key(&self, key: &str) -> Option<String> {
        match key {
            "merge.mesh.auto_merge" => Some(self.auto_merge.clone()),
            "merge.mesh.overlapping_regions" => Some(self.overlapping_regions.clone()),
            "merge.mesh.require_validation" => Some(self.require_validation.to_string()),
            "merge.mesh.allow_local_remesh" => Some(self.allow_local_remesh.to_string()),
            "merge.mesh.allow_permutation" => Some(self.allow_permutation.to_string()),
            "merge.mesh.require_check_mesh" => Some(self.require_check_mesh.to_string()),
            "merge.mesh.unknown_origin" => Some(self.unknown_origin.clone()),
            "merge.mesh.authoritative_paths" => Some(self.authoritative_paths.join(",")),
            _ => None,
        }
    }

    pub(crate) fn set_key(&mut self, key: &str, value: &str) -> Result<bool> {
        let mut next = self.clone();
        let parse_bool = |v: &str| {
            v.trim()
                .parse::<bool>()
                .map_err(|_| TalosError::InvalidOperation(format!("{key} must be true or false")))
        };
        match key {
            "merge.mesh.auto_merge" => next.auto_merge = value.trim().to_string(),
            "merge.mesh.overlapping_regions" => next.overlapping_regions = value.trim().to_string(),
            "merge.mesh.require_validation" => next.require_validation = parse_bool(value)?,
            "merge.mesh.allow_local_remesh" => next.allow_local_remesh = parse_bool(value)?,
            "merge.mesh.allow_permutation" => next.allow_permutation = parse_bool(value)?,
            "merge.mesh.require_check_mesh" => next.require_check_mesh = parse_bool(value)?,
            "merge.mesh.unknown_origin" => next.unknown_origin = value.trim().to_string(),
            "merge.mesh.authoritative_paths" => {
                next.authoritative_paths = value
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            _ => return Ok(false),
        }
        next.validate()?;
        *self = next;
        Ok(true)
    }

    pub(crate) fn unset_key(&mut self, key: &str) -> Option<bool> {
        let defaults = Self::default();
        match key {
            "merge.mesh.auto_merge" => {
                Some(std::mem::replace(&mut self.auto_merge, defaults.auto_merge) != "independent")
            }
            "merge.mesh.overlapping_regions" => Some(
                std::mem::replace(&mut self.overlapping_regions, defaults.overlapping_regions)
                    != "review",
            ),
            "merge.mesh.require_validation" => {
                Some(!std::mem::replace(&mut self.require_validation, true))
            }
            "merge.mesh.allow_local_remesh" => {
                Some(std::mem::replace(&mut self.allow_local_remesh, false))
            }
            "merge.mesh.allow_permutation" => {
                Some(std::mem::replace(&mut self.allow_permutation, false))
            }
            "merge.mesh.require_check_mesh" => {
                Some(std::mem::replace(&mut self.require_check_mesh, false))
            }
            "merge.mesh.unknown_origin" => Some(
                std::mem::replace(&mut self.unknown_origin, defaults.unknown_origin) != "review",
            ),
            "merge.mesh.authoritative_paths" => {
                Some(!std::mem::take(&mut self.authoritative_paths).is_empty())
            }
            _ => None,
        }
    }
}
