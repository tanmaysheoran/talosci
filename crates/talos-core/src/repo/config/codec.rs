use serde::{Deserialize, Serialize};

use super::boolean;
use crate::error::Result;
use crate::mesh::{MeshCodecConfig, DEFAULT_MAX_MESH_BYTES};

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
    /// Opt in to cutting ZIP and compound files at member and stream boundaries when that
    /// stores fewer new bytes. The layout stays `raw-cdc`, and `[codec.mesh]` does not apply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adaptive: bool,
}

impl CodecSection {
    fn flag(&mut self, key: &str) -> Option<&mut bool> {
        match key {
            "codec.adaptive" => Some(&mut self.adaptive),
            "codec.ugrid" => Some(&mut self.ugrid),
            "codec.polymesh_delta" => Some(&mut self.polymesh_delta),
            _ => None,
        }
    }

    pub(super) fn get_key(&self, key: &str) -> Option<String> {
        self.clone().flag(key).map(|value| value.to_string())
    }

    pub(super) fn set_key(&mut self, key: &str, value: &str) -> Result<bool> {
        let Some(flag) = self.flag(key) else {
            return Ok(false);
        };
        *flag = boolean(key, value)?;
        Ok(true)
    }

    pub(super) fn unset_key(&mut self, key: &str) -> Option<bool> {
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
