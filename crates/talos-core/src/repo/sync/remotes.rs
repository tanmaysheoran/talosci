use super::*;

impl TalosRepo {
    pub fn remote_add(
        &mut self,
        name: &str,
        url: &str,
        endpoint: Option<String>,
        region: Option<String>,
    ) -> Result<RemoteSpec> {
        if name.trim().is_empty() {
            return Err(TalosError::InvalidOperation(
                "remote name cannot be empty".into(),
            ));
        }
        let spec = RemoteSpec {
            url: url.to_string(),
            endpoint,
            region,
        };
        let _guard = self.write_lock()?;
        self.config = self.live_config();
        self.config.remotes.insert(name.to_string(), spec.clone());
        self.config.save(&self.common_dir.join(CONFIG_FILE))?;
        Ok(spec)
    }

    pub fn remote_remove(&mut self, name: &str) -> Result<bool> {
        let _guard = self.write_lock()?;
        self.config = self.live_config();
        let removed = self.config.remotes.remove(name).is_some();
        if removed {
            self.config.save(&self.common_dir.join(CONFIG_FILE))?;
        }
        Ok(removed)
    }

    pub fn remote_list(&self) -> BTreeMap<String, RemoteSpec> {
        self.live_config().remotes
    }

    pub fn get_remote(&self, name: &str) -> Result<RemoteSpec> {
        self.live_config()
            .remotes
            .get(name)
            .cloned()
            .ok_or_else(|| TalosError::InvalidOperation(format!("unknown remote '{name}'")))
    }

    pub fn check_remote_allowed(&self, url: &str) -> Result<()> {
        if self.live_config().repo.offline && is_network_url(url) {
            return Err(TalosError::OfflineMode(format!(
                "refusing network remote '{url}' while repo.offline = true"
            )));
        }
        Ok(())
    }

    /// Push a local branch to a configured `LocalFsRemote` (`file://` or directory path).
    pub fn push_local_remote(&self, remote_name: &str, branch: Option<&str>) -> Result<SyncReport> {
        self.push_local_remote_with_lease(remote_name, branch, None)
    }

    /// Pull a branch from a configured `LocalFsRemote` (`file://` or directory path).
    pub fn pull_local_remote(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        lazy: bool,
    ) -> Result<SyncReport> {
        let spec = self.get_remote(remote_name)?;
        self.check_remote_allowed(&spec.url)?;
        if is_network_url(&spec.url) {
            return Err(TalosError::InvalidOperation(format!(
                "remote '{remote_name}' uses network URL '{}'; use the S3/R2 sync driver",
                spec.url
            )));
        }
        let target_branch = match branch {
            Some(b) => b.to_string(),
            None => self.read_head()?.0.unwrap_or_else(|| "main".to_string()),
        };
        let backend = LocalFsRemote::open_or_create(strip_file_url(&spec.url))?;
        pull_from_backend(self, &backend, remote_name, &target_branch, lazy)
    }

    /// Clone a repository from a `LocalFsRemote` (`file://` or directory path) into `dest`.
    pub fn clone_local_remote(
        source_url: &str,
        dest: impl AsRef<Path>,
        branch: &str,
        lazy: bool,
    ) -> Result<(Self, SyncReport)> {
        if is_network_url(source_url) {
            return Err(TalosError::InvalidOperation(format!(
                "source URL '{source_url}' requires network S3/R2 driver"
            )));
        }
        let dest = dest.as_ref();
        if dest.is_symlink()
            || (dest.try_exists()? && (!dest.is_dir() || fs::read_dir(dest)?.next().is_some()))
        {
            return Err(TalosError::InvalidOperation(
                "clone destination must be an empty directory".into(),
            ));
        }
        let mut repo = Self::init(dest, false)?;
        fs::remove_file(dest.join(".talosignore"))?;
        repo.remote_add("origin", source_url, None, None)?;
        let report = repo.pull_local_remote("origin", Some(branch), lazy)?;
        if repo.read_head()?.0.as_deref() != Some(branch) {
            repo.checkout(branch, lazy, false)?;
        }

        Ok((repo, report))
    }
}
