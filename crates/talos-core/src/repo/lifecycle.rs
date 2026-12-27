use super::*;

impl TalosRepo {
    /// Initialize a new standalone `.talos/` repository at `root`.
    pub fn init(root: impl AsRef<Path>, offline: bool) -> Result<Self> {
        durability::establish_directory(root.as_ref())?;
        let root = root.as_ref().canonicalize()?;
        let talos_dir = root.join(TALOS_DIR);
        if talos_dir.is_symlink() || talos_dir.exists() {
            return Err(TalosError::RepoAlreadyExists(root));
        }

        for owned in ["store/chunks", "store/objects", "audit"] {
            durability::create_dir_all_durable(&root, &talos_dir.join(owned))?;
        }

        let mut config = RepoConfig::default();
        config.repo.offline = offline;
        config.save(&talos_dir.join(CONFIG_FILE))?;
        atomic_write(&talos_dir.join(HEAD_FILE), b"ref: refs/heads/main\n")?;

        let talosignore_path = root.join(".talosignore");
        if !talosignore_path.exists() {
            atomic_write(&talosignore_path, DEFAULT_TALOSIGNORE.as_bytes())?;
        }

        let (chunks, objects) = open_stores(&talos_dir, &config)?;
        let index = SqliteIndex::open(&talos_dir.join(INDEX_FILE))?;
        let audit = AuditLedger::open(&talos_dir.join(AUDIT_FILE))?;
        durability::sync_parent_chain(&talos_dir.join(AUDIT_FILE), &root)?;

        Ok(Self {
            root,
            common_dir: talos_dir.clone(),
            talos_dir,
            chunks,
            objects,
            index,
            audit,
            config,
            author_offset: None,
        })
    }

    /// Open an existing repository at `start_path` or any ancestor directory.
    pub fn open(start_path: impl AsRef<Path>) -> Result<Self> {
        let mut cur = start_path
            .as_ref()
            .canonicalize()
            .unwrap_or_else(|_| start_path.as_ref().to_path_buf());
        if cur.is_file() {
            cur = cur.parent().map(Path::to_path_buf).unwrap_or(cur);
        }
        loop {
            let candidate = cur.join(TALOS_DIR);
            if candidate.is_symlink() {
                return Err(TalosError::InvalidOperation(
                    "symbolic link at .talos".into(),
                ));
            }
            if candidate.is_dir() {
                let common = Self::worktree_common_dir(&candidate)?;
                let _guard = Self::lock_repository(&common)?;
                if Self::worktree_common_dir(&candidate)? != common {
                    return Err(TalosError::InvalidOperation(
                        "worktree locator changed while opening the repository".into(),
                    ));
                }
                let repo = Self::open_at(cur, candidate, common)?;
                repo.recover_workspace()?;
                repo.flush_pending_ref_audit()?;
                return Ok(repo);
            }
            if !cur.pop() {
                return Err(TalosError::RepoNotFound(start_path.as_ref().to_path_buf()));
            }
        }
    }

    pub(in crate::repo) fn lock_repository(common_dir: &Path) -> Result<File> {
        let path = common_dir.join("write.lock");
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        fs2::FileExt::lock_exclusive(&file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;

            let held = file.metadata()?;
            let current = fs::symlink_metadata(&path)?;
            if held.dev() != current.dev() || held.ino() != current.ino() {
                return Err(TalosError::InvalidOperation(
                    "repository write lock changed while waiting for it".into(),
                ));
            }
        }
        Ok(file)
    }

    fn open_at(root: PathBuf, talos_dir: PathBuf, common_dir: PathBuf) -> Result<Self> {
        let mut index = SqliteIndex::open(&common_dir.join(INDEX_FILE))?;
        if common_dir != talos_dir {
            let id = index
                .worktree_rows()?
                .into_iter()
                .find_map(|(id, path)| (Path::new(&path) == root).then_some(id))
                .ok_or_else(|| {
                    TalosError::InvalidOperation("unregistered linked worktree".into())
                })?;
            index.use_worktree(id);
        }
        let audit = AuditLedger::open(&common_dir.join(AUDIT_FILE))?;
        let config = RepoConfig::load(&common_dir.join(CONFIG_FILE))?;
        let (chunks, objects) = open_stores(&common_dir, &config)?;
        Ok(Self {
            root,
            talos_dir,
            common_dir,
            chunks,
            objects,
            index,
            audit,
            config,
            author_offset: None,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn talos_dir(&self) -> &Path {
        &self.talos_dir
    }

    pub fn config(&self) -> &RepoConfig {
        &self.config
    }

    pub fn chunks(&self) -> &FsChunkStore {
        &self.chunks
    }

    pub fn objects(&self) -> &FsObjectStore {
        &self.objects
    }

    pub fn index(&self) -> &SqliteIndex {
        &self.index
    }

    pub fn audit_usage(&self) -> Result<BTreeMap<String, f64>> {
        self.audit.usage_by_actor()
    }
}

fn open_stores(common_dir: &Path, config: &RepoConfig) -> Result<(FsChunkStore, FsObjectStore)> {
    let store = common_dir.join("store");
    durability::ensure_directory(&store)?;
    let physical = store.canonicalize()?;
    let container = physical.parent().unwrap_or(&physical);
    let owner = container
        .file_name()
        .filter(|name| *name == TALOS_DIR)
        .and_then(|_| container.parent())
        .unwrap_or(container);
    let mut chunks = FsChunkStore::owned_by(store.join("chunks"), owner.to_path_buf())?;
    (chunks.gpu, chunks.backend) =
        config.compute_preferences(&GlobalConfig::load().unwrap_or_default());
    let objects = FsObjectStore::owned_by(store.join("objects"), owner.to_path_buf())?;
    Ok((chunks, objects))
}
