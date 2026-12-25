//! Repository configuration (`.talos/config.toml`) and global user configuration
//! (`~/.config/talos/config.toml`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cas::atomic_write;
use crate::error::{Result, TalosError};
use crate::mesh::{MeshCodecConfig, DEFAULT_MAX_MESH_BYTES};

pub const DEFAULT_LAZY_THRESHOLD_BYTES: u64 = 50 * 1024 * 1024;

mod global;
mod identity;
mod mesh_merge;

#[cfg(test)]
mod tests;

pub use global::{global_config_dir, global_config_path, GlobalConfig};
pub use identity::{format_author, validate_user_email, validate_user_name, UserSection};
pub use mesh_merge::{MergeMeshSection, MergeSection, MeshRecipePolicy};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ComputeSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<bool>,
}

impl ComputeSection {
    fn is_empty(&self) -> bool {
        self.gpu.is_none()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistorySection {
    /// Store this machine's UTC offset in snapshots recorded under your own identity. On by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_offset: Option<bool>,
}

impl HistorySection {
    fn is_empty(&self) -> bool {
        self.record_offset.is_none()
    }
}

fn first_nonempty(candidates: &[Option<&str>]) -> String {
    candidates
        .iter()
        .flatten()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or("engineer")
        .to_string()
}

fn boolean(key: &str, value: &str) -> Result<bool> {
    value
        .trim()
        .parse()
        .map_err(|_| TalosError::InvalidOperation(format!("{key} must be true or false")))
}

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
    #[serde(default)]
    pub polymesh_delta: bool,
    /// Opt in to `ugrid-v1` for binary AFLR3 meshes. `[codec.mesh]` still applies:
    /// `enabled = false` and `max_bytes` also keep UGRID files raw.
    #[serde(default)]
    pub ugrid: bool,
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
    pub gc: GcSection,
    #[serde(default)]
    pub repo: RepoSection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor: Option<String>,
    #[serde(default)]
    pub codec: CodecSection,
    #[serde(default, skip_serializing_if = "MergeSection::is_default")]
    pub merge: MergeSection,
    #[serde(default, skip_serializing_if = "ComputeSection::is_empty")]
    pub compute: ComputeSection,
    #[serde(default, skip_serializing_if = "HistorySection::is_empty")]
    pub history: HistorySection,
    #[serde(default)]
    pub remotes: BTreeMap<String, RemoteSpec>,
}

const DEFAULT_RETENTION_DAYS: u32 = 30;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct GcSection {
    pub retention_days: u32,
}

impl Default for GcSection {
    fn default() -> Self {
        Self {
            retention_days: DEFAULT_RETENTION_DAYS,
        }
    }
}

impl RepoConfig {
    fn shared(&self) -> global::Shared<'_> {
        global::Shared {
            user: &self.user,
            editor: &self.editor,
            compute: &self.compute,
            history: &self.history,
        }
    }

    fn shared_mut(&mut self) -> global::SharedMut<'_> {
        global::SharedMut {
            user: &mut self.user,
            editor: &mut self.editor,
            compute: &mut self.compute,
            history: &mut self.history,
        }
    }

    pub(crate) fn gpu_preference(&self) -> Option<bool> {
        self.compute
            .gpu
            .or_else(|| GlobalConfig::load().ok()?.compute.gpu)
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path)?;
        let config: Self = toml::from_str(&text)?;
        config.merge.mesh.validate()?;
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        atomic_write(path, text.as_bytes())
    }

    pub fn get_key(&self, key: &str) -> Result<Option<String>> {
        if let Some(val) = self.shared().get(key) {
            return Ok(val);
        }
        if let Some(val) = self.merge.mesh.get_key(key) {
            return Ok(Some(val));
        }
        match key {
            "gc.retention_days" => Ok(Some(self.gc.retention_days.to_string())),
            "codec.ugrid" => Ok(Some(self.codec.ugrid.to_string())),
            "codec.polymesh_delta" => Ok(Some(self.codec.polymesh_delta.to_string())),
            _ => Err(TalosError::InvalidOperation(format!(
                "unsupported config key '{key}'"
            ))),
        }
    }

    pub fn set_key(&mut self, key: &str, value: &str) -> Result<()> {
        if self.shared_mut().set(key, value)? {
            return Ok(());
        }
        if self.merge.mesh.set_key(key, value)? {
            return Ok(());
        }
        match key {
            "gc.retention_days" => {
                self.gc.retention_days = value.parse().map_err(|_| {
                    TalosError::InvalidOperation(
                        "gc.retention_days must be a nonnegative integer".into(),
                    )
                })?;
            }
            "codec.ugrid" => self.codec.ugrid = boolean(key, value)?,
            "codec.polymesh_delta" => self.codec.polymesh_delta = boolean(key, value)?,
            _ => {
                return Err(TalosError::InvalidOperation(format!(
                    "unsupported config key '{key}'"
                )))
            }
        }
        Ok(())
    }

    pub fn unset_key(&mut self, key: &str) -> Result<bool> {
        if let Some(changed) = self.shared_mut().unset(key) {
            return Ok(changed);
        }
        if let Some(changed) = self.merge.mesh.unset_key(key) {
            return Ok(changed);
        }
        match key {
            "gc.retention_days" => Ok(std::mem::replace(
                &mut self.gc.retention_days,
                DEFAULT_RETENTION_DAYS,
            ) != DEFAULT_RETENTION_DAYS),
            "codec.ugrid" => Ok(std::mem::take(&mut self.codec.ugrid)),
            "codec.polymesh_delta" => Ok(std::mem::take(&mut self.codec.polymesh_delta)),
            _ => Err(TalosError::InvalidOperation(format!(
                "unsupported config key '{key}'"
            ))),
        }
    }

    pub fn merged_user(&self, global: &GlobalConfig) -> UserSection {
        UserSection {
            name: self
                .user
                .as_ref()
                .and_then(|u| u.name.clone())
                .or_else(|| global.user.as_ref().and_then(|u| u.name.clone())),
            email: self
                .user
                .as_ref()
                .and_then(|u| u.email.clone())
                .or_else(|| global.user.as_ref().and_then(|u| u.email.clone())),
        }
    }

    pub fn has_explicit_identity(&self, global: &GlobalConfig, env_author: Option<&str>) -> bool {
        if env_author
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some()
        {
            return true;
        }
        !self.merged_user(global).is_empty()
    }

    /// Resolution order:
    /// 1. `TALOS_AUTHOR` env var (CLI `--author` is handled by caller before this)
    /// 2. repo `[user]` / global `[user]` (repo overrides global per field)
    /// 3. legacy `repo.default_author`
    /// 4. `$USER`, then `"engineer"`
    pub fn resolve_author(
        &self,
        global: &GlobalConfig,
        env_author: Option<&str>,
        env_user: Option<&str>,
    ) -> String {
        let user = self.merged_user(global);
        let formatted = format_author(user.name.as_deref(), user.email.as_deref());
        first_nonempty(&[
            env_author,
            formatted.as_deref(),
            Some(&self.repo.default_author),
            env_user,
        ])
    }

    /// Stable lock owner key: prefers email, else name, else `TALOS_AUTHOR`, else legacy `default_author`, else `$USER`/`engineer`.
    pub fn resolve_lock_owner(
        &self,
        global: &GlobalConfig,
        env_author: Option<&str>,
        env_user: Option<&str>,
    ) -> String {
        let user = self.merged_user(global);
        first_nonempty(&[
            user.email.as_deref(),
            user.name.as_deref(),
            env_author,
            Some(&self.repo.default_author),
            env_user,
        ])
    }

    pub fn owns_lock(
        &self,
        global: &GlobalConfig,
        env_author: Option<&str>,
        env_user: Option<&str>,
        lock_owner: &str,
    ) -> bool {
        let current = self.resolve_lock_owner(global, env_author, env_user);
        if lock_owner == current {
            return true;
        }
        let legacy = self.repo.default_author.trim();
        !legacy.is_empty() && lock_owner == legacy
    }

    pub fn mesh_codec_config(&self) -> MeshCodecConfig {
        MeshCodecConfig {
            enabled: self.codec.mesh.enabled,
            max_bytes: self.codec.mesh.max_bytes,
            enforce_min_size: true,
            enforce_size_gate: true,
            force_roundtrip_mismatch: false,
            ugrid: self.codec.ugrid,
        }
    }
}
