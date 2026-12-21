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
}

pub(super) fn get_shared_key(
    user: &Option<UserSection>,
    editor: &Option<String>,
    compute: &ComputeSection,
    key: &str,
) -> Option<Option<String>> {
    match key {
        "core.editor" => Some(editor.clone()),
        "compute.gpu" => Some(compute.gpu.map(|v| v.to_string())),
        "user.name" => Some(user.as_ref().and_then(|u| u.name.clone())),
        "user.email" => Some(user.as_ref().and_then(|u| u.email.clone())),
        _ => None,
    }
}

pub(super) fn set_shared_key(
    user: &mut Option<UserSection>,
    editor: &mut Option<String>,
    compute: &mut ComputeSection,
    key: &str,
    value: &str,
) -> Result<bool> {
    match key {
        "core.editor" => *editor = Some(value.to_owned()),
        "compute.gpu" => compute.gpu = Some(boolean(key, value)?),
        "user.name" => {
            user.get_or_insert_with(UserSection::default).name = Some(validate_user_name(value)?);
        }
        "user.email" => {
            user.get_or_insert_with(UserSection::default).email = Some(validate_user_email(value)?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(super) fn unset_shared_key(
    user: &mut Option<UserSection>,
    editor: &mut Option<String>,
    compute: &mut ComputeSection,
    key: &str,
) -> Option<bool> {
    let changed = match key {
        "core.editor" => editor.take().is_some(),
        "compute.gpu" => compute.gpu.take().is_some(),
        "user.name" => user.as_mut().and_then(|u| u.name.take()).is_some(),
        "user.email" => user.as_mut().and_then(|u| u.email.take()).is_some(),
        _ => return None,
    };
    if user.as_ref().is_some_and(UserSection::is_empty) {
        *user = None;
    }
    Some(changed)
}

fn unsupported_global(key: &str) -> TalosError {
    TalosError::InvalidOperation(format!(
        "unsupported config key '{key}' (supported: user.name, user.email, compute.gpu, core.editor)"
    ))
}

impl GlobalConfig {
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
        get_shared_key(&self.user, &self.editor, &self.compute, key)
            .ok_or_else(|| unsupported_global(key))
    }

    pub fn set_key(&mut self, key: &str, value: &str) -> Result<()> {
        if !set_shared_key(
            &mut self.user,
            &mut self.editor,
            &mut self.compute,
            key,
            value,
        )? {
            return Err(unsupported_global(key));
        }
        Ok(())
    }

    pub fn unset_key(&mut self, key: &str) -> Result<bool> {
        unset_shared_key(&mut self.user, &mut self.editor, &mut self.compute, key)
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
