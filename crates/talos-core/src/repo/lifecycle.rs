use super::*;

impl TalosRepo {
    /// Initialize a new standalone `.talos/` repository at `root`.
    pub fn init(root: impl AsRef<Path>, offline: bool) -> Result<Self> {
        fs::create_dir_all(root.as_ref())?;
        let root = root.as_ref().canonicalize()?;
        let talos_dir = root.join(TALOS_DIR);
        if talos_dir.is_symlink() || talos_dir.exists() {
            return Err(TalosError::RepoAlreadyExists(root));
        }

        fs::create_dir_all(talos_dir.join("store/chunks"))?;
        fs::create_dir_all(talos_dir.join("store/objects"))?;
        fs::create_dir_all(talos_dir.join("audit"))?;

        let mut config = RepoConfig::default();
        config.repo.offline = offline;
        config.save(&talos_dir.join(CONFIG_FILE))?;
        atomic_write(&talos_dir.join(HEAD_FILE), b"ref: refs/heads/main\n")?;

        let talosignore_path = root.join(".talosignore");
        if !talosignore_path.exists() {
            atomic_write(&talosignore_path, DEFAULT_TALOSIGNORE.as_bytes())?;
        }

        let mut chunks = FsChunkStore::new(talos_dir.join("store/chunks"))?;
        chunks.gpu = config.gpu_preference();
        let objects = FsObjectStore::new(talos_dir.join("store/objects"))?;
        let index = SqliteIndex::open(&talos_dir.join(INDEX_FILE))?;
        let audit = AuditLedger::open(&talos_dir.join(AUDIT_FILE))?;

        Ok(Self {
            root,
            common_dir: talos_dir.clone(),
            talos_dir,
            chunks,
            objects,
            index,
            audit,
            config,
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
                let repo = Self::open_at(cur, candidate)?;
                let _guard = repo.write_lock()?;
                repo.flush_pending_ref_audit()?;
                return Ok(repo);
            }
            if !cur.pop() {
                return Err(TalosError::RepoNotFound(start_path.as_ref().to_path_buf()));
            }
        }
    }

    pub(super) fn open_at(root: PathBuf, talos_dir: PathBuf) -> Result<Self> {
        let common_dir = Self::worktree_common_dir(&talos_dir)?;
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
        let mut chunks = FsChunkStore::new(common_dir.join("store/chunks"))?;
        chunks.gpu = config.gpu_preference();
        let objects = FsObjectStore::new(common_dir.join("store/objects"))?;
        Ok(Self {
            root,
            talos_dir,
            common_dir,
            chunks,
            objects,
            index,
            audit,
            config,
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
