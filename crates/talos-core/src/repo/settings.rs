use super::*;
use crate::repo::config::GpuBackend;

impl TalosRepo {
    pub(in crate::repo) fn live_config(&self) -> RepoConfig {
        RepoConfig::load(&self.common_dir.join(CONFIG_FILE)).unwrap_or_else(|_| self.config.clone())
    }

    fn identity_context(&self) -> (RepoConfig, GlobalConfig, Option<String>, Option<String>) {
        (
            self.live_config(),
            GlobalConfig::load().unwrap_or_default(),
            std::env::var("TALOS_AUTHOR").ok(),
            std::env::var("USER").ok(),
        )
    }

    pub fn effective_author(&self) -> String {
        let (cfg, global, env_author, env_user) = self.identity_context();
        cfg.resolve_author(&global, env_author.as_deref(), env_user.as_deref())
    }

    pub(in crate::repo) fn records_offset(&self) -> bool {
        let local = RepoConfig::load(&self.common_dir.join(CONFIG_FILE));
        match local.map(|config| config.history.record_offset) {
            Ok(Some(choice)) => choice,
            Ok(None) => GlobalConfig::load()
                .is_ok_and(|global| global.history.record_offset.unwrap_or(true)),
            Err(_) => false,
        }
    }

    pub fn has_explicit_identity(&self) -> bool {
        let (cfg, global, env_author, _) = self.identity_context();
        cfg.has_explicit_identity(&global, env_author.as_deref())
    }

    pub fn effective_lock_owner(&self) -> String {
        let (cfg, global, env_author, env_user) = self.identity_context();
        cfg.resolve_lock_owner(&global, env_author.as_deref(), env_user.as_deref())
    }

    pub fn owns_lock(&self, lock_owner: &str) -> bool {
        let (cfg, global, env_author, env_user) = self.identity_context();
        cfg.owns_lock(
            &global,
            env_author.as_deref(),
            env_user.as_deref(),
            lock_owner,
        )
    }

    pub fn config_get(&self, key: &str, global_only: bool) -> Result<Option<String>> {
        let global = GlobalConfig::load()?;
        if global_only {
            return global.get_key(key);
        }
        if let Some(val) = self.live_config().get_key(key)? {
            return Ok(Some(val));
        }
        global.get_key(key)
    }

    /// Override the preference for this handle only. Never affects other projects.
    pub fn set_gpu_preference(&mut self, gpu: bool) {
        self.chunks.gpu_override = Some(gpu);
    }

    /// Save the project's mesh settings together using the normal atomic config write.
    pub fn configure_mesh(&mut self, gpu: Option<bool>, ugrid: bool, polymesh: bool) -> Result<()> {
        self.configure_mesh_settings(gpu, ugrid, polymesh, None)
    }

    /// Save the project's mesh settings together. An absent backend inherits the machine setting.
    pub fn configure_mesh_backend(
        &mut self,
        gpu: Option<bool>,
        ugrid: bool,
        polymesh: bool,
        backend: Option<GpuBackend>,
    ) -> Result<()> {
        self.configure_mesh_settings(gpu, ugrid, polymesh, Some(backend))
    }

    fn configure_mesh_settings(
        &mut self,
        gpu: Option<bool>,
        ugrid: bool,
        polymesh: bool,
        backend_update: Option<Option<GpuBackend>>,
    ) -> Result<()> {
        self.mutate_local_config(|config| {
            config.compute.gpu = gpu;
            config.codec.ugrid = ugrid;
            config.codec.polymesh_delta = polymesh;
            if let Some(backend) = backend_update {
                config.compute.backend = backend;
            }
            Ok(())
        })
    }

    fn mutate_local_config<T>(
        &mut self,
        edit: impl FnOnce(&mut RepoConfig) -> Result<T>,
    ) -> Result<T> {
        let _guard = self.write_lock()?;
        let mut config = self.live_config();
        let out = edit(&mut config)?;
        config.save(&self.common_dir.join(CONFIG_FILE))?;
        (self.chunks.gpu, self.chunks.backend) =
            config.compute_preferences(&GlobalConfig::load().unwrap_or_default());
        self.config = config;
        Ok(out)
    }

    fn mutate_config<T>(
        &mut self,
        global: bool,
        edit_global: impl FnOnce(&mut GlobalConfig) -> Result<T>,
        edit_local: impl FnOnce(&mut RepoConfig) -> Result<T>,
    ) -> Result<T> {
        if global {
            let mut g = GlobalConfig::load()?;
            let out = edit_global(&mut g)?;
            g.save()?;
            (self.chunks.gpu, self.chunks.backend) = self.live_config().compute_preferences(&g);
            Ok(out)
        } else {
            self.mutate_local_config(edit_local)
        }
    }

    pub fn config_set(&mut self, key: &str, value: &str, global: bool) -> Result<()> {
        self.mutate_config(global, |g| g.set_key(key, value), |c| c.set_key(key, value))
    }

    pub fn config_unset(&mut self, key: &str, global: bool) -> Result<bool> {
        self.mutate_config(global, |g| g.unset_key(key), |c| c.unset_key(key))
    }

    pub fn config_list(&self, global_only: bool) -> Result<BTreeMap<String, String>> {
        let global = GlobalConfig::load()?;
        let mut out = BTreeMap::new();
        let local = (!global_only).then(|| self.live_config());
        for key in [
            "compute.gpu",
            "compute.backend",
            "user.name",
            "user.email",
            "core.editor",
            "history.record_offset",
        ] {
            let value = match &local {
                Some(cfg) => cfg.get_key(key)?.or(global.get_key(key)?),
                None => global.get_key(key)?,
            };
            if let Some(value) = value {
                out.insert(key.into(), value);
            }
        }
        if let Some(cfg) = local {
            out.insert(
                "gc.retention_days".into(),
                cfg.gc.retention_days.to_string(),
            );
            if let Some(adaptive) = cfg.codec.adaptive {
                out.insert("codec.adaptive".into(), adaptive.to_string());
            }
            for key in ["codec.ugrid", "codec.polymesh_delta"] {
                if cfg.get_key(key)?.as_deref() == Some("true") {
                    out.insert(key.into(), "true".into());
                }
            }
        }
        Ok(out)
    }
}
