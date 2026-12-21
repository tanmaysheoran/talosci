use super::*;

impl TalosRepo {
    /// Chunk, classify, optionally encode meshes, store, and stage paths.
    pub fn add(&self, raw_paths: &[String], opts: &AddOptions) -> Result<Vec<AddedFileReport>> {
        self.transition(|_| self.stage_paths(raw_paths, opts))
    }

    pub(in crate::repo) fn stage_paths(
        &self,
        raw_paths: &[String],
        opts: &AddOptions,
    ) -> Result<Vec<AddedFileReport>> {
        let ignore = IgnoreMatcher::load(&self.root)?;
        let (branch_opt, head) = self.read_head()?;
        let cur_branch = branch_opt.unwrap_or_else(|| "detached".to_string());

        let head_tree_entries = self.entries(head)?;
        let staged_additions = self
            .index
            .list_staging()?
            .into_iter()
            .map(|row| row.path)
            .filter(|path| !head_tree_entries.contains_key(path))
            .collect::<HashSet<_>>();
        let mut targets: BTreeSet<String> = BTreeSet::new();
        for raw in raw_paths {
            let trimmed = raw.trim();
            if trimmed == "." || trimmed == "./" || trimmed.is_empty() {
                targets.extend(self.walk_workspace(&ignore)?);
                for tracked in head_tree_entries.keys().chain(&staged_additions) {
                    if !self.abs_path(tracked).exists() {
                        let is_lazy_unhydrated = self
                            .index
                            .get_working_stat(tracked)?
                            .map(|ws| !ws.hydrated)
                            .unwrap_or(false);
                        if !is_lazy_unhydrated {
                            targets.insert(tracked.clone());
                        }
                    }
                }
                continue;
            }
            let rel = self.normalize_rel_path(trimmed)?;
            let abs = self.checked_file(&rel)?;
            let prefix = format!("{rel}/");
            if abs.is_dir() {
                for entry in walkdir::WalkDir::new(&abs) {
                    let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
                    if entry.file_type().is_file() {
                        let r = self.normalize_rel_path(&entry.path().to_string_lossy())?;
                        if !ignore.is_ignored(&r) {
                            targets.insert(r);
                        }
                    }
                }
                for tracked in head_tree_entries.keys().chain(&staged_additions) {
                    if tracked.starts_with(&prefix) && !self.abs_path(tracked).exists() {
                        let is_lazy = self
                            .index
                            .get_working_stat(tracked)?
                            .is_some_and(|ws| !ws.hydrated);
                        if !is_lazy {
                            targets.insert(tracked.clone());
                        }
                    }
                }
            } else {
                let mut matched_dir = false;
                for tracked in head_tree_entries.keys().chain(&staged_additions) {
                    if tracked.starts_with(&prefix) && !self.abs_path(tracked).exists() {
                        let is_lazy = self
                            .index
                            .get_working_stat(tracked)?
                            .is_some_and(|ws| !ws.hydrated);
                        if !is_lazy {
                            targets.insert(tracked.clone());
                            matched_dir = true;
                        }
                    }
                }
                if !matched_dir {
                    targets.insert(rel);
                }
            }
        }

        let conflicts = self.index.list_conflicts()?;
        for conflict in &conflicts {
            if targets.contains(&conflict.path) && self.is_binary_conflict(conflict)? {
                return Err(TalosError::MergeConflict(format!(
                    "choose --ours or --theirs for {}",
                    conflict.path
                )));
            }
        }
        let mut mesh_layouts =
            self.prepare_polymesh_layouts(&targets, &ignore, &head_tree_entries, &cur_branch, opts);
        let mut reports = Vec::new();
        for rel in targets {
            if ignore.is_ignored(&rel) {
                continue;
            }
            if let Some(lock) = self.index.get_lock(&rel)? {
                if lock.branch != cur_branch || !self.owns_lock(&lock.owner) {
                    return Err(TalosError::PathLocked {
                        path: rel,
                        owner: lock.owner,
                        branch: lock.branch,
                    });
                }
            }

            let abs = self.checked_file(&rel)?;
            if !abs.exists() {
                if head_tree_entries.contains_key(&rel) {
                    self.stage_entry(&rel, None)?;
                    self.index.delete_working_stat(&rel)?;
                    continue;
                } else if staged_additions.contains(&rel) {
                    self.index.delete_staging(&rel)?;
                    self.index.delete_working_stat(&rel)?;
                    continue;
                } else {
                    return Err(TalosError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("path not found: {rel}"),
                    )));
                }
            }

            if !conflicts.is_empty() {
                self.index.delete_conflict(&rel)?;
            }
            let layout = mesh_layouts.remove(&rel);
            if let Some(rep) =
                self.ingest_and_stage_file(&rel, &abs, &head_tree_entries, opts, layout)?
            {
                reports.push(rep);
            }
        }

        Ok(reports)
    }

    pub(in crate::repo) fn ingest_and_stage_file(
        &self,
        rel_path: &str,
        abs_path: &Path,
        head_entries: &BTreeMap<String, TreeEntry>,
        opts: &AddOptions,
        prepared_layout: Option<Layout>,
    ) -> Result<Option<AddedFileReport>> {
        let meta = fs::metadata(abs_path)?;
        let size_bytes = meta.len();
        let mtime_ns = file_mtime_ns(&meta);

        let existing_head = head_entries.get(rel_path);
        let hydration = if opts.lazy || size_bytes >= self.config.repo.lazy_threshold_bytes {
            Hydration::Lazy
        } else if let Some(he) = existing_head {
            he.hydration
        } else {
            Hydration::Eager
        };

        if !opts.force_raw_cdc && opts.codec_override.is_none() && prepared_layout.is_none() {
            if let (Some(he), Some(ws)) = (existing_head, self.index.get_working_stat(rel_path)?) {
                if he.hydration == hydration
                    && matches_working_stat(&ws, he.artifact_id, abs_path, &meta)?
                {
                    self.index.delete_staging(rel_path)?;
                    return Ok(None);
                }
            }
        }

        let mapped = mapped_file(abs_path, size_bytes)?;
        let bytes = mapped.as_deref().unwrap_or_default();

        let mut codec_cfg = opts
            .codec_override
            .clone()
            .unwrap_or_else(|| self.config.mesh_codec_config());
        if opts.force_raw_cdc {
            codec_cfg.enabled = false;
        }

        let (artifact_id, artifact, encoding, fallback_reason) = match prepared_layout {
            Some(layout)
                if layout.size_bytes == bytes.len() as u64
                    && layout.content_hash == Hash::of_bytes(bytes) =>
            {
                self.store_ingested_layout(
                    ArtifactKind::classify(rel_path, bytes),
                    layout,
                    None,
                    None,
                )?
            }
            _ => self.ingest_bytes_with_config(rel_path, bytes, &codec_cfg)?,
        };

        self.index.upsert_working_stat(&WorkingStatRow {
            path: rel_path.to_string(),
            mtime_ns,
            size_bytes,
            artifact_id,
            content_hash: artifact.content_hash,
            hydrated: true,
        })?;

        if let Some(he) = existing_head {
            if he.artifact_id == artifact_id && he.hydration == hydration {
                self.index.delete_staging(rel_path)?;
                return Ok(None);
            }
        }

        let op = if existing_head.is_some() {
            "modify"
        } else {
            "add"
        };

        self.index.upsert_staging(&StagingRow {
            path: rel_path.to_string(),
            artifact_id: Some(artifact_id),
            hydration,
            op: op.to_string(),
        })?;

        Ok(Some(AddedFileReport {
            path: rel_path.to_string(),
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes,
            kind: artifact.kind,
            encoding,
            hydration,
            fallback_reason,
        }))
    }
}
