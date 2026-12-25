use serde::{Deserialize, Serialize};

use super::boolean;
use crate::error::{Result, TalosError};
use crate::mesh::{MeshCodecConfig, DEFAULT_MAX_MESH_BYTES};

const AUTO: &str = "auto";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshCodecSection {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
}

fn default_true() -> bool {
    true
}

fn default_max_bytes() -> usize {
    DEFAULT_MAX_MESH_BYTES
}

impl Default for MeshCodecSection {
    fn default() -> Self {
        Self {
            enabled: true,
            max_bytes: DEFAULT_MAX_MESH_BYTES,
        }
    }
}

/// Files that structure-aware storage is considered for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdaptiveScope {
    None,
    /// Families that met the storage and restore-time bar, currently STEP.
    Qualified,
    All,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CodecSection {
    #[serde(default)]
    pub mesh: MeshCodecSection,
    #[serde(default)]
    pub polymesh_delta: bool,
    /// Opt in to `ugrid-v1` for binary AFLR3 meshes. `[codec.mesh]` still applies:
    /// `enabled = false` and `max_bytes` also keep UGRID files raw.
    #[serde(default)]
    pub ugrid: bool,
    /// Compare structure-aware storage with ordinary chunks and keep the cheaper one. `true` covers
    /// every file and `false` none. Unset, shown as `auto`, covers the qualified families.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive: Option<bool>,
}

impl CodecSection {
    fn flag(&mut self, key: &str) -> Option<&mut bool> {
        match key {
            "codec.ugrid" => Some(&mut self.ugrid),
            "codec.polymesh_delta" => Some(&mut self.polymesh_delta),
            _ => None,
        }
    }

    pub fn adaptive_scope(&self) -> AdaptiveScope {
        match self.adaptive {
            None => AdaptiveScope::Qualified,
            Some(true) => AdaptiveScope::All,
            Some(false) => AdaptiveScope::None,
        }
    }

    pub(super) fn get_key(&self, key: &str) -> Option<String> {
        if key == "codec.adaptive" {
            let value = self.adaptive.map(|adaptive| adaptive.to_string());
            return Some(value.unwrap_or_else(|| AUTO.into()));
        }
        self.clone().flag(key).map(|value| value.to_string())
    }

    pub(super) fn set_key(&mut self, key: &str, value: &str) -> Result<bool> {
        if key == "codec.adaptive" {
            self.adaptive = match value.trim() {
                AUTO => None,
                "true" => Some(true),
                "false" => Some(false),
                _ => {
                    return Err(TalosError::InvalidOperation(format!(
                        "{key} must be auto, true or false"
                    )))
                }
            };
            return Ok(true);
        }
        let Some(flag) = self.flag(key) else {
            return Ok(false);
        };
        *flag = boolean(key, value)?;
        Ok(true)
    }

    pub(super) fn unset_key(&mut self, key: &str) -> Option<bool> {
        if key == "codec.adaptive" {
            return Some(self.adaptive.take().is_some());
        }
        self.flag(key).map(std::mem::take)
    }

    pub(super) fn mesh_config(&self) -> MeshCodecConfig {
        MeshCodecConfig {
            enabled: self.mesh.enabled,
            max_bytes: self.mesh.max_bytes,
            enforce_min_size: true,
            enforce_size_gate: true,
            force_roundtrip_mismatch: false,
            ugrid: self.ugrid,
        }
    }
}
