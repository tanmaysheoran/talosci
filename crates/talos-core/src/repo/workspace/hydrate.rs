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
                self.index
                    .list_working_stats()?
                    .into_iter()
                    .filter(|w| !w.hydrated)
                    .map(|w| w.path)
                    .collect()
            } else {
                raw_paths
                    .iter()
                    .map(|p| self.normalize_rel_path(p))
                    .collect::<Result<Vec<_>>>()?
            };

            let mut hydrated = Vec::new();

            let local_remotes: Vec<_> = self
                .live_config()
                .remotes
                .values()
                .filter(|spec| !is_network_url(&spec.url))
                .map(|spec| LocalFsRemote::open(strip_file_url(&spec.url)))
                .collect();
            for rel in target_paths {
                let entry = entry_map.get(rel.as_str()).ok_or_else(|| {
                    TalosError::InvalidOperation(format!("path '{rel}' is not tracked in HEAD"))
                })?;
                let art: Artifact = self.objects.get(&entry.artifact_id)?;
                let layout = self.load_layout(&art.content_hash)?;
                let abs = self.checked_file(&rel)?;
                let stat = self.index.get_working_stat(&rel)?;
                if abs.try_exists()? && hash_file(&abs)? != art.content_hash {
                    return Err(TalosError::InvalidOperation(format!(
                        "modified file would be overwritten: {rel}"
                    )));
                }
                if !abs.try_exists()?
                    && !stat.is_some_and(|s| !s.hydrated && s.artifact_id == entry.artifact_id)
                {
                    return Err(TalosError::InvalidOperation(format!(
                        "file was deleted; use restore for {rel}"
                    )));
                }
                for hash in layout.referenced_chunks() {
                    if self.chunks.exists(&hash) {
                        continue;
                    }
                    let key = chunk_key(&hash);
                    for remote in &local_remotes {
                        if remote.exists(&key)? {
                            self.chunks.put_framed_verified(&hash, &remote.get(&key)?)?;
                            break;
                        }
                    }
                }
                work.prepare(&rel, Some(entry.artifact_id), true, false)?;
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
