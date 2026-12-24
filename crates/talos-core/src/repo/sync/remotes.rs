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

pub struct HostedClone {
    temp: tempfile::TempDir,
    owner: same_file::Handle,
    staged: same_file::Handle,
    dest: PathBuf,
    existing: Option<same_file::Handle>,
}

impl HostedClone {
    pub fn prepare(dest: &Path) -> Result<Self> {
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = dest.file_name().ok_or_else(|| {
            TalosError::InvalidOperation("clone requires a destination name".into())
        })?;
        durability::establish_directory(parent)?;
        let parent = parent.canonicalize()?;
        let dest = parent.join(name);
        let existing = empty_directory(&dest)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".talos-clone-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let temp = builder.tempdir_in(parent)?;
        let owner = same_file::Handle::from_path(temp.path())?;
        let root = temp.path().join("result");
        fs::create_dir(&root)?;
        let staged = same_file::Handle::from_path(&root)?;
        Ok(Self {
            temp,
            dest,
            existing,
            owner,
            staged,
        })
    }

    pub fn root(&self) -> PathBuf {
        self.temp.path().join("result")
    }

    pub fn publish(self) -> Result<()> {
        let root = self.root();
        if !self.owns_staging() || !fs::symlink_metadata(root.join(TALOS_DIR))?.is_dir() {
            return Err(TalosError::InvalidOperation("clone is incomplete".into()));
        }
        if empty_directory(&self.dest)? != self.existing {
            return Err(TalosError::InvalidOperation(
                "clone destination changed".into(),
            ));
        }
        durability::publish_directory(&root, &self.dest)
    }

    fn owns_staging(&self) -> bool {
        same_directory(self.temp.path(), &self.owner) && same_directory(&self.root(), &self.staged)
    }
}

impl Drop for HostedClone {
    fn drop(&mut self) {
        if !self.owns_staging() {
            self.temp.disable_cleanup(true);
            if same_directory(self.temp.path(), &self.owner) {
                let _ = fs::remove_dir(self.temp.path());
            }
        }
    }
}

fn same_directory(path: &Path, expected: &same_file::Handle) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
        && same_file::Handle::from_path(path).is_ok_and(|handle| &handle == expected)
}

fn empty_directory(path: &Path) -> Result<Option<same_file::Handle>> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(meta) if meta.is_dir() && fs::read_dir(path)?.next().is_none() => {
            Ok(Some(same_file::Handle::from_path(path)?))
        }
        Ok(_) => Err(TalosError::InvalidOperation(format!(
            "clone destination '{}' must be an empty directory",
            path.display()
        ))),
    }
}
