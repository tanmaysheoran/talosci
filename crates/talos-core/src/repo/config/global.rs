use std::path::PathBuf;

use super::*;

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
pub struct GlobalConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor: Option<String>,
    #[serde(default, skip_serializing_if = "ComputeSection::is_empty")]
    pub compute: ComputeSection,
    #[serde(default, skip_serializing_if = "HistorySection::is_empty")]
    pub history: HistorySection,
}

pub(super) struct Shared<'a> {
    pub(super) user: &'a Option<UserSection>,
    pub(super) editor: &'a Option<String>,
    pub(super) compute: &'a ComputeSection,
    pub(super) history: &'a HistorySection,
}

impl Shared<'_> {
    pub(super) fn get(&self, key: &str) -> Option<Option<String>> {
        match key {
            "core.editor" => Some(self.editor.clone()),
            "compute.gpu" => Some(self.compute.gpu.map(|v| v.to_string())),
            "compute.backend" => Some(self.compute.backend.map(|v| v.as_str().to_owned())),
            "history.record_offset" => Some(self.history.record_offset.map(|v| v.to_string())),
            "user.name" => Some(self.user.as_ref().and_then(|u| u.name.clone())),
            "user.email" => Some(self.user.as_ref().and_then(|u| u.email.clone())),
            _ => None,
        }
    }
}

pub(super) struct SharedMut<'a> {
    pub(super) user: &'a mut Option<UserSection>,
    pub(super) editor: &'a mut Option<String>,
    pub(super) compute: &'a mut ComputeSection,
    pub(super) history: &'a mut HistorySection,
}

impl SharedMut<'_> {
    pub(super) fn set(self, key: &str, value: &str) -> Result<bool> {
        match key {
            "core.editor" => *self.editor = Some(value.to_owned()),
            "compute.gpu" => self.compute.gpu = Some(boolean(key, value)?),
            "compute.backend" => self.compute.backend = Some(GpuBackend::parse(value)?),
            "history.record_offset" => self.history.record_offset = Some(boolean(key, value)?),
            "user.name" => {
                self.user.get_or_insert_with(UserSection::default).name =
                    Some(validate_user_name(value)?);
            }
            "user.email" => {
                self.user.get_or_insert_with(UserSection::default).email =
                    Some(validate_user_email(value)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn unset(self, key: &str) -> Option<bool> {
        let changed = match key {
            "core.editor" => self.editor.take().is_some(),
            "compute.gpu" => self.compute.gpu.take().is_some(),
            "compute.backend" => self.compute.backend.take().is_some(),
            "history.record_offset" => self.history.record_offset.take().is_some(),
            "user.name" => self.user.as_mut().and_then(|u| u.name.take()).is_some(),
            "user.email" => self.user.as_mut().and_then(|u| u.email.take()).is_some(),
            _ => return None,
        };
        if self.user.as_ref().is_some_and(UserSection::is_empty) {
            *self.user = None;
        }
        Some(changed)
    }
}

fn unsupported_global(key: &str) -> TalosError {
    TalosError::InvalidOperation(format!(
        "unsupported config key '{key}' (supported: user.name, user.email, compute.gpu, compute.backend, core.editor, history.record_offset)"
    ))
}

impl GlobalConfig {
    fn shared(&self) -> Shared<'_> {
        Shared {
            user: &self.user,
            editor: &self.editor,
            compute: &self.compute,
            history: &self.history,
        }
    }

    fn shared_mut(&mut self) -> SharedMut<'_> {
        SharedMut {
            user: &mut self.user,
            editor: &mut self.editor,
            compute: &mut self.compute,
            history: &mut self.history,
        }
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        Ok(toml::from_str(&fs::read_to_string(path)?)?)
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&global_config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        atomic_write(path, toml::to_string_pretty(self)?.as_bytes())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&global_config_path())
    }

    pub fn get_key(&self, key: &str) -> Result<Option<String>> {
        self.shared()
            .get(key)
            .ok_or_else(|| unsupported_global(key))
    }

    pub fn set_key(&mut self, key: &str, value: &str) -> Result<()> {
        if !self.shared_mut().set(key, value)? {
            return Err(unsupported_global(key));
        }
        Ok(())
    }

    pub fn unset_key(&mut self, key: &str) -> Result<bool> {
        self.shared_mut()
            .unset(key)
            .ok_or_else(|| unsupported_global(key))
    }

    pub fn effective_author(&self, env_author: Option<&str>, env_user: Option<&str>) -> String {
        first_nonempty(&[
            env_author,
            self.user
                .as_ref()
                .and_then(|u| format_author(u.name.as_deref(), u.email.as_deref()))
                .as_deref(),
            env_user,
        ])
    }
}
