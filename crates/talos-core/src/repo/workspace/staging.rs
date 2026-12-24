use super::file_mode;
use super::*;
use crate::cas::durability::{checkpoint, Event};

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
        let mut prefixes: Vec<String> = Vec::new();
        for raw in raw_paths {
            let trimmed = raw.trim();
            if trimmed == "." || trimmed == "./" || trimmed.is_empty() {
                prefixes.push(String::new());
                targets.extend(head_tree_entries.keys().chain(&staged_additions).cloned());
                continue;
            }
            let rel = self.normalize_rel_path(trimmed)?;
            let abs = self.checked_leaf(&rel)?;
            let prefix = format!("{rel}/");
            let tracked = head_tree_entries
                .keys()
                .chain(&staged_additions)
                .filter(|path| path.starts_with(&prefix));
            if fs::symlink_metadata(&abs).is_ok_and(|meta| meta.is_dir()) {
                targets.extend(tracked.cloned());
                prefixes.push(prefix);
            } else if !file_mode::present(&abs)? && tracked.clone().next().is_some() {
                targets.extend(tracked.cloned());
            } else {
                targets.insert(rel);
            }
        }
        if !prefixes.is_empty() {
            prefixes.sort();
            prefixes.dedup_by(|next, kept| next.starts_with(kept.as_str()));
            targets.extend(self.walk_workspace(&ignore)?.into_iter().filter(|path| {
                let after = prefixes.partition_point(|prefix| prefix <= path);
                after > 0 && path.starts_with(&prefixes[after - 1])
            }));
        }
        targets.retain(|rel| {
            !rel.split('/').any(ignore::reserved)
                && (head_tree_entries.contains_key(rel)
                    || staged_additions.contains(rel)
                    || !ignore.is_ignored(rel))
        });

        self.guard_mesh_paths_on_stage(&targets)?;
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
            self.prepare_polymesh_layouts(&targets, &head_tree_entries, &cur_branch, opts)?;
        let mut reports = Vec::new();
        for rel in targets.iter().cloned() {
            if let Some(lock) = self.index.get_lock(&rel)? {
                if lock.branch != cur_branch || !self.owns_lock(&lock.owner) {
                    return Err(TalosError::PathLocked {
                        path: rel,
                        owner: lock.owner,
                        branch: lock.branch,
                    });
                }
            }

            let abs = self.checked_leaf(&rel)?;
            if !file_mode::present(&abs)? || fs::symlink_metadata(&abs)?.is_dir() {
                if self
                    .index
                    .get_working_stat(&rel)?
                    .is_some_and(|s| !s.hydrated)
                {
                    continue;
                }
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

        self.invalidate_mesh_inputs(&targets)?;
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
        let meta = fs::symlink_metadata(abs_path)?;
        let mode = file_mode::mode(&meta)?;
        let size_bytes = meta.len();
        let mtime_ns = file_mtime_ns(&meta);

        let existing_head = head_entries.get(rel_path);
        let hydration = if mode == file_mode::LINK {
            Hydration::Eager
        } else if opts.lazy || size_bytes >= self.config.repo.lazy_threshold_bytes {
            Hydration::Lazy
        } else if let Some(he) = existing_head {
            he.hydration
        } else {
            Hydration::Eager
        };

        if !opts.force_raw_cdc && opts.codec_override.is_none() && prepared_layout.is_none() {
            if let (Some(he), Some(ws)) = (existing_head, self.index.get_working_stat(rel_path)?) {
                if mode != file_mode::LINK
                    && he.mode == mode
                    && he.hydration == hydration
                    && matches_working_stat(&ws, he.artifact_id, abs_path, &meta)?
                {
                    self.index.delete_staging(rel_path)?;
                    return Ok(None);
                }
            }
        }

        let link = (mode == file_mode::LINK)
            .then(|| file_mode::link_bytes(abs_path))
            .transpose()?;
        let mapped = if link.is_none() {
            mapped_file(abs_path, size_bytes)?
        } else {
            None
        };
        let bytes = link.as_deref().or(mapped.as_deref()).unwrap_or_default();

        let mut codec_cfg = opts
            .codec_override
            .clone()
            .unwrap_or_else(|| self.config.mesh_codec_config());
        if opts.force_raw_cdc {
            codec_cfg.enabled = false;
        }
        let previous_encoding = if opts.force_raw_cdc && link.is_none() {
            self.index
                .get_layout(&Hash::of_bytes(bytes))?
                .map(|row| row.encoding)
        } else {
            None
        };

        let (artifact_id, artifact, encoding, fallback_reason) = if let Some(target) = &link {
            self.ingest_link(rel_path, target)?
        } else {
            match prepared_layout {
                Some(layout)
                    if layout.size_bytes == bytes.len() as u64
                        && layout.content_hash == Hash::of_bytes(bytes) =>
                {
                    self.store_ingested_layout(
                        ArtifactKind::classify(rel_path, bytes),
                        layout,
                        None,
                        None,
                        ChunkOrigin::Prepared,
                    )?
                }
                _ => self.ingest_bytes_with_policy(
                    rel_path,
                    bytes,
                    &codec_cfg,
                    opts.force_raw_cdc || opts.codec_override.is_some(),
                )?,
            }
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
            if he.artifact_id == artifact_id && he.hydration == hydration && he.mode == mode {
                self.index.delete_staging(rel_path)?;
                if opts.force_raw_cdc
                    && previous_encoding.as_deref() != Some(crate::cas::ENCODING_RAW_CDC)
                {
                    return Ok(Some(AddedFileReport {
                        path: rel_path.to_string(),
                        artifact_id,
                        content_hash: artifact.content_hash,
                        size_bytes,
                        kind: artifact.kind,
                        encoding,
                        hydration,
                        fallback_reason,
                    }));
                }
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
            mode: mode.into(),
        })?;
        checkpoint(Event::StagingWritten, abs_path)?;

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
