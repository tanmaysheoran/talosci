//! Repository configuration (`.talos/config.toml`) and global user configuration
//! (`~/.config/talos/config.toml`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cas::atomic_write;
use crate::error::{Result, TalosError};
use crate::mesh::{MeshCodecConfig, DEFAULT_MAX_MESH_BYTES};

pub const DEFAULT_LAZY_THRESHOLD_BYTES: u64 = 50 * 1024 * 1024; // 50 MiB

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

impl UserSection {
    pub fn is_empty(&self) -> bool {
        self.name.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self
                .email
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
    }
}

pub fn validate_user_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TalosError::InvalidOperation(
            "user.name cannot be empty".into(),
        ));
    }
    if trimmed.contains(['<', '>', '\n', '\r']) {
        return Err(TalosError::InvalidOperation(
            "user.name cannot contain '<', '>', or newlines".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_user_email(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(TalosError::InvalidOperation(
            "user.email must be a valid email without spaces".into(),
        ));
    }
    if trimmed.contains(['<', '>', '\n', '\r']) {
        return Err(TalosError::InvalidOperation(
            "user.email cannot contain '<', '>', or newlines".into(),
        ));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(TalosError::InvalidOperation(
            "user.email must contain '@'".into(),
        ));
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return Err(TalosError::InvalidOperation(
            "user.email must be a valid email address".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn format_author(name: Option<&str>, email: Option<&str>) -> Option<String> {
    let n = name.map(str::trim).filter(|s| !s.is_empty());
    let e = email.map(str::trim).filter(|s| !s.is_empty());
    match (n, e) {
        (Some(n), Some(e)) => Some(format!("{n} <{e}>")),
        (Some(n), None) => Some(n.to_string()),
        (None, Some(e)) => Some(e.to_string()),
        (None, None) => None,
    }
}

pub fn global_config_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("TALOS_CONFIG_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("talos")
}

pub fn global_config_path() -> PathBuf {
    global_config_dir().join("config.toml")
}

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

fn boolean(key: &str, value: &str) -> Result<bool> {
    value
        .trim()
        .parse()
        .map_err(|_| TalosError::InvalidOperation(format!("{key} must be true or false")))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlobalConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserSection>,
    #[serde(default, skip_serializing_if = "ComputeSection::is_empty")]
    pub compute: ComputeSection,
}

impl GlobalConfig {
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path)?;
        Ok(toml::from_str(&text)?)
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&global_config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self)?;
        atomic_write(path, text.as_bytes())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&global_config_path())
    }

    pub fn get_key(&self, key: &str) -> Result<Option<String>> {
        match key {
            "compute.gpu" => Ok(self.compute.gpu.map(|v| v.to_string())),
            "user.name" => Ok(self.user.as_ref().and_then(|u| u.name.clone())),
            "user.email" => Ok(self.user.as_ref().and_then(|u| u.email.clone())),
            _ => Err(TalosError::InvalidOperation(format!(
                "unsupported config key '{key}' (supported: user.name, user.email, compute.gpu)"
            ))),
        }
    }

    pub fn set_key(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "compute.gpu" => {
                self.compute.gpu = Some(boolean(key, value)?);
                Ok(())
            }
            "user.name" => {
                let valid = validate_user_name(value)?;
                self.user.get_or_insert_with(UserSection::default).name = Some(valid);
                Ok(())
            }
            "user.email" => {
                let valid = validate_user_email(value)?;
                self.user.get_or_insert_with(UserSection::default).email = Some(valid);
                Ok(())
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unsupported config key '{key}' (supported: user.name, user.email, compute.gpu)"
            ))),
        }
    }

    pub fn unset_key(&mut self, key: &str) -> Result<bool> {
        let changed = match key {
            "compute.gpu" => self.compute.gpu.take().is_some(),
            "user.name" => self.user.as_mut().and_then(|u| u.name.take()).is_some(),
            "user.email" => self.user.as_mut().and_then(|u| u.email.take()).is_some(),
            _ => {
                return Err(TalosError::InvalidOperation(format!(
                    "unsupported config key '{key}' (supported: user.name, user.email, compute.gpu)"
                )))
            }
        };
        if self
            .user
            .as_ref()
            .map(UserSection::is_empty)
            .unwrap_or(false)
        {
            self.user = None;
        }
        Ok(changed)
    }

    pub fn effective_author(&self, env_author: Option<&str>, env_user: Option<&str>) -> String {
        if let Some(a) = env_author.map(str::trim).filter(|s| !s.is_empty()) {
            return a.to_string();
        }
        if let Some(user) = self.user.as_ref() {
            if let Some(formatted) = format_author(user.name.as_deref(), user.email.as_deref()) {
                return formatted;
            }
        }
        if let Some(u) = env_user.map(str::trim).filter(|s| !s.is_empty()) {
            return u.to_string();
        }
        "engineer".to_string()
    }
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
    pub repo: RepoSection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserSection>,
    #[serde(default)]
    pub codec: CodecSection,
    #[serde(default, skip_serializing_if = "ComputeSection::is_empty")]
    pub compute: ComputeSection,
    #[serde(default)]
    pub remotes: BTreeMap<String, RemoteSpec>,
}

impl RepoConfig {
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
        Ok(toml::from_str(&text)?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        atomic_write(path, text.as_bytes())
    }

    pub fn get_key(&self, key: &str) -> Result<Option<String>> {
        match key {
            "compute.gpu" => Ok(self.compute.gpu.map(|v| v.to_string())),
            "codec.ugrid" => Ok(Some(self.codec.ugrid.to_string())),
            "codec.polymesh_delta" => Ok(Some(self.codec.polymesh_delta.to_string())),
            "user.name" => Ok(self.user.as_ref().and_then(|u| u.name.clone())),
            "user.email" => Ok(self.user.as_ref().and_then(|u| u.email.clone())),
            _ => Err(TalosError::InvalidOperation(format!(
                "unsupported config key '{key}'"
            ))),
        }
    }

    pub fn set_key(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "compute.gpu" => {
                self.compute.gpu = Some(boolean(key, value)?);
                Ok(())
            }
            "codec.ugrid" => {
                self.codec.ugrid = boolean(key, value)?;
                Ok(())
            }
            "codec.polymesh_delta" => {
                self.codec.polymesh_delta = boolean(key, value)?;
                Ok(())
            }
            "user.name" => {
                let valid = validate_user_name(value)?;
                self.user.get_or_insert_with(UserSection::default).name = Some(valid);
                Ok(())
            }
            "user.email" => {
                let valid = validate_user_email(value)?;
                self.user.get_or_insert_with(UserSection::default).email = Some(valid);
                Ok(())
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unsupported config key '{key}'"
            ))),
        }
    }

    pub fn unset_key(&mut self, key: &str) -> Result<bool> {
        let changed = match key {
            "compute.gpu" => self.compute.gpu.take().is_some(),
            "codec.ugrid" => std::mem::take(&mut self.codec.ugrid),
            "codec.polymesh_delta" => std::mem::take(&mut self.codec.polymesh_delta),
            "user.name" => self.user.as_mut().and_then(|u| u.name.take()).is_some(),
            "user.email" => self.user.as_mut().and_then(|u| u.email.take()).is_some(),
            _ => {
                return Err(TalosError::InvalidOperation(format!(
                    "unsupported config key '{key}'"
                )))
            }
        };
        if self
            .user
            .as_ref()
            .map(UserSection::is_empty)
            .unwrap_or(false)
        {
            self.user = None;
        }
        Ok(changed)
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
        if let Some(a) = env_author.map(str::trim).filter(|s| !s.is_empty()) {
            return a.to_string();
        }
        let user = self.merged_user(global);
        if let Some(formatted) = format_author(user.name.as_deref(), user.email.as_deref()) {
            return formatted;
        }
        let legacy = self.repo.default_author.trim();
        if !legacy.is_empty() {
            return legacy.to_string();
        }
        if let Some(u) = env_user.map(str::trim).filter(|s| !s.is_empty()) {
            return u.to_string();
        }
        "engineer".to_string()
    }

    /// Stable lock owner key: prefers email, else name, else `TALOS_AUTHOR`, else legacy `default_author`, else `$USER`/`engineer`.
    pub fn resolve_lock_owner(
        &self,
        global: &GlobalConfig,
        env_author: Option<&str>,
        env_user: Option<&str>,
    ) -> String {
        let user = self.merged_user(global);
        if let Some(e) = user
            .email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return e.to_string();
        }
        if let Some(n) = user
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return n.to_string();
        }
        if let Some(a) = env_author.map(str::trim).filter(|s| !s.is_empty()) {
            return a.to_string();
        }
        let legacy = self.repo.default_author.trim();
        if !legacy.is_empty() {
            return legacy.to_string();
        }
        if let Some(u) = env_user.map(str::trim).filter(|s| !s.is_empty()) {
            return u.to_string();
        }
        "engineer".to_string()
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
        // Treat legacy locks owned by the repo's default_author as the current user's own
        // when the user has since configured `[user]` name/email.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in_codecs_default_off_in_older_repos() {
        let config: RepoConfig = toml::from_str("[codec.mesh]\nenabled = false").unwrap();
        assert!(!config.codec.polymesh_delta);
        assert!(!config.codec.ugrid);
        assert!(!config.codec.mesh.enabled);
    }

    #[test]
    fn author_resolution_order() {
        let mut repo = RepoConfig::default();
        repo.repo.default_author = "legacy-dev".into();
        let mut global = GlobalConfig::default();

        // Legacy fallback when no [user] and no env
        assert_eq!(
            repo.resolve_author(&global, None, Some("osuser")),
            "legacy-dev"
        );

        // Global [user] beats legacy default_author
        global.set_key("user.name", "Ada Lovelace").unwrap();
        assert_eq!(
            repo.resolve_author(&global, None, Some("osuser")),
            "Ada Lovelace"
        );

        global.set_key("user.email", "ada@example.com").unwrap();
        assert_eq!(
            repo.resolve_author(&global, None, Some("osuser")),
            "Ada Lovelace <ada@example.com>"
        );

        // Repo [user] overrides global [user] per field
        repo.set_key("user.email", "ada@motorsport.org").unwrap();
        assert_eq!(
            repo.resolve_author(&global, None, Some("osuser")),
            "Ada Lovelace <ada@motorsport.org>"
        );

        repo.set_key("user.name", "A. Lovelace").unwrap();
        assert_eq!(
            repo.resolve_author(&global, None, Some("osuser")),
            "A. Lovelace <ada@motorsport.org>"
        );

        // TALOS_AUTHOR overrides repo and global [user]
        assert_eq!(
            repo.resolve_author(&global, Some("CI Bot <ci@x.com>"), Some("osuser")),
            "CI Bot <ci@x.com>"
        );

        // Empty legacy falls back to $USER then "engineer"
        let mut bare = RepoConfig::default();
        bare.repo.default_author = "".into();
        let empty_global = GlobalConfig::default();
        assert_eq!(
            bare.resolve_author(&empty_global, None, Some("osuser")),
            "osuser"
        );
        assert_eq!(bare.resolve_author(&empty_global, None, None), "engineer");
    }

    #[test]
    fn validation_rejects_bad_name_and_email() {
        assert!(validate_user_name("").is_err());
        assert!(validate_user_name("   ").is_err());
        assert!(validate_user_name("Ada <bad>").is_err());
        assert!(validate_user_name("Ada\nLovelace").is_err());
        assert_eq!(
            validate_user_name("  Ada Lovelace  ").unwrap(),
            "Ada Lovelace"
        );

        assert!(validate_user_email("not-an-email").is_err());
        assert!(validate_user_email("ada @example.com").is_err());
        assert!(validate_user_email("@example.com").is_err());
        assert!(validate_user_email("ada@").is_err());
        assert_eq!(
            validate_user_email("ada@example.com").unwrap(),
            "ada@example.com"
        );
    }

    #[test]
    fn lock_owner_prefers_email_and_recognizes_legacy_owner() {
        let mut repo = RepoConfig::default();
        repo.repo.default_author = "tanmay".into();
        let mut global = GlobalConfig::default();
        global.set_key("user.name", "Tanmay").unwrap();
        global.set_key("user.email", "tanmay@example.com").unwrap();

        assert_eq!(
            repo.resolve_lock_owner(&global, None, Some("tanmay")),
            "tanmay@example.com"
        );
        assert!(repo.owns_lock(&global, None, Some("tanmay"), "tanmay@example.com"));
        assert!(repo.owns_lock(&global, None, Some("tanmay"), "tanmay"));
        assert!(!repo.owns_lock(&global, None, Some("tanmay"), "other@example.com"));
    }
}
