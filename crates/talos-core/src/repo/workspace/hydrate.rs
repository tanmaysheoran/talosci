use super::file_mode;
use super::*;

impl TalosRepo {
    /// Materialize lazy unhydrated paths on demand from current HEAD.
    pub fn hydrate(&self, raw_paths: &[String]) -> Result<Vec<String>> {
        self.transition(|work| {
            let Some(tree) = self.head_tree()? else {
                return Ok(Vec::new());
            };
            let entry_map = tree.entry_map();

            let target_paths: Vec<String> = if raw_paths.is_empty() {
                let sparse = self.sparse_rules()?;
                self.index
                    .list_working_stats()?
                    .into_iter()
                    .filter(|w| !w.hydrated && sparse.includes(&w.path))
                    .map(|w| w.path)
                    .collect()
            } else {
                raw_paths
                    .iter()
                    .map(|p| self.normalize_rel_path(p))
                    .collect::<Result<Vec<_>>>()?
            };

            let mut hydrated = Vec::new();

            let config = self.live_config();
            let remotes: Vec<Box<dyn RemoteBackend>> = config
                .remotes
                .values()
                .filter_map(|spec| {
                    if !is_network_url(&spec.url) {
                        Some(Box::new(LocalFsRemote::open(strip_file_url(&spec.url)))
                            as Box<dyn RemoteBackend>)
                    } else if !config.repo.offline && spec.url.starts_with("ssh://") {
                        Some(
                            crate::remote::SshRemote::open(&spec.url)
                                .map(|remote| Box::new(remote) as Box<dyn RemoteBackend>)
                                .ok()?,
                        )
                    } else {
                        None
                    }
                })
                .collect();
            for rel in target_paths {
                let entry = entry_map.get(rel.as_str()).ok_or_else(|| {
                    TalosError::InvalidOperation(format!("path '{rel}' is not tracked in HEAD"))
                })?;
                let art: Artifact = self.objects.get(&entry.artifact_id)?;
                let layout = self.load_layout(&art.content_hash)?;
                let abs = self.checked_leaf(&rel)?;
                let stat = self.index.get_working_stat(&rel)?;
                let present = file_mode::present(&abs)?;
                if present
                    && (file_mode::mode(&fs::symlink_metadata(&abs)?)? != entry.mode
                        || file_mode::content_hash(&abs, &entry.mode)? != art.content_hash)
                {
                    return Err(TalosError::InvalidOperation(format!(
                        "modified file would be overwritten: {rel}"
                    )));
                }
                if !present
                    && !stat.is_some_and(|s| !s.hydrated && s.artifact_id == entry.artifact_id)
                {
                    return Err(TalosError::InvalidOperation(format!(
                        "file was deleted; use restore for {rel}"
                    )));
                }
                let mut reused = Vec::new();
                for hash in layout.referenced_chunks() {
                    if self.has_raw_blob("chunk", &hash)? {
                        reused.push(hash);
                        continue;
                    }
                    let key = chunk_key(&hash);
                    for remote in &remotes {
                        if remote.exists(&key)? {
                            self.chunks.put_framed_verified(&hash, &remote.get(&key)?)?;
                            break;
                        }
                    }
                }
                self.chunks.confirm(&reused)?;
                work.prepare(&rel, Some(entry), true, false)?;
                hydrated.push(rel);
            }
            work.apply()?;
            for path in &hydrated {
                self.refresh_stat(entry_map[path.as_str()], true)?;
            }
            Ok(hydrated)
        })
    }
}
