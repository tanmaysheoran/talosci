//! Repository configuration (`.talos/config.toml`) per PLAN.md §1.4 & MESH_CODEC_PLAN.md §10.2.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cas::atomic_write;
use crate::error::Result;
use crate::mesh::{MeshCodecConfig, DEFAULT_MAX_MESH_BYTES};

pub const DEFAULT_LAZY_THRESHOLD_BYTES: u64 = 50 * 1024 * 1024; // 50 MiB

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoSection {
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub telemetry: bool,
    #[serde(default = "default_author")]
    pub default_author: String,
    #[serde(default = "default_lazy_threshold")]
    pub lazy_threshold_bytes: u64,
}

fn default_author() -> String {
    std::env::var("TALOS_AUTHOR")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "engineer".to_string())
}

fn default_lazy_threshold() -> u64 {
    DEFAULT_LAZY_THRESHOLD_BYTES
}

impl Default for RepoSection {
    fn default() -> Self {
        Self {
            offline: false,
            telemetry: false,
            default_author: default_author(),
            lazy_threshold_bytes: DEFAULT_LAZY_THRESHOLD_BYTES,
        }
    }
}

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteSpec {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepoConfig {
    #[serde(default)]
    pub repo: RepoSection,
    #[serde(default)]
    pub codec: CodecSection,
    #[serde(default)]
    pub remotes: BTreeMap<String, RemoteSpec>,
}

impl RepoConfig {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path)?;
        Ok(toml::from_str(&text)?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        atomic_write(path, text.as_bytes())
    }

    pub fn mesh_codec_config(&self) -> MeshCodecConfig {
        MeshCodecConfig {
            enabled: self.codec.mesh.enabled,
            max_bytes: self.codec.mesh.max_bytes,
            enforce_min_size: true,
            enforce_size_gate: true,
            force_roundtrip_mismatch: false,
        }
    }
}
