use super::*;
use crate::repo::workspace::file_mode;

const TEXT_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchFile {
    path: String,
    before: Option<Hash>,
    after: Option<Hash>,
    mode: String,
    hydration: Hydration,
    diff: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExchangePatch {
    version: u32,
    files: Vec<PatchFile>,
}

fn ensure_text(path: &str, bytes: &[u8]) -> Result<()> {
    if bytes.len() > TEXT_LIMIT
        || bytes.contains(&0)
        || std::str::from_utf8(bytes).is_err()
        || ArtifactKind::classify(path, bytes).is_binary_non_mergeable()
    {
        return Err(invalid(format!(
            "patch exchange requires a small text file: '{path}'"
        )));
    }
    Ok(())
}

impl TalosRepo {
    pub fn export_patch(&self, base: &str, target: &str, output: &Path) -> Result<usize> {
        let left = self.entries(Some(self.resolve_rev(base)?))?;
        let right = self.entries(Some(self.resolve_rev(target)?))?;
        let mut files = Vec::new();
        for path in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
            let old = left.get(path);
            let new = right.get(path);
            if old == new {
                continue;
            }
            portable_path(path)?;
            let entry = new.or(old).expect("path present in one tree");
            if !patch_mode(&entry.mode)
                || old
                    .zip(new)
                    .is_some_and(|(a, b)| a.mode != b.mode || a.hydration != b.hydration)
            {
                return Err(invalid(format!(
                    "patch exchange cannot encode metadata changes at '{path}'"
                )));
            }
            let before = old
                .map(|entry| self.read_artifact_bytes(&entry.artifact_id))
                .transpose()?
                .unwrap_or_default();
            let after = new
                .map(|entry| self.read_artifact_bytes(&entry.artifact_id))
                .transpose()?
                .unwrap_or_default();
            ensure_text(path, &before)?;
            ensure_text(path, &after)?;
            if old.is_some() && new.is_some() && before == after {
                continue;
            }
            let patch = diffy::DiffOptions::new()
                .set_original_filename(format!("a/{path}"))
                .set_modified_filename(format!("b/{path}"))
                .create_patch_bytes(&before, &after);
            files.push(PatchFile {
                path: path.clone(),
                before: old.map(|_| Hash::of_bytes(&before)),
                after: new.map(|_| Hash::of_bytes(&after)),
                mode: entry.mode.clone(),
                hydration: entry.hydration,
                diff: String::from_utf8(patch.to_bytes()).map_err(|e| invalid(e.to_string()))?,
            });
        }
        let count = files.len();
        output_file(output, |file| {
            serde_json::to_writer_pretty(file, &ExchangePatch { version: 1, files })?;
            Ok(())
        })?;
        Ok(count)
    }

    pub fn apply_patch(&self, input: &Path) -> Result<Vec<String>> {
        let patch: ExchangePatch = serde_json::from_reader(File::open(input)?)?;
        if patch.version != 1 {
            return Err(invalid("unsupported exchange patch version"));
        }
        self.transition(|work| {
            self.require_idle()?;
            let staged = self.staged_entries()?;
            let head = self.entries(self.read_head()?.1)?;
            let mut paths = BTreeSet::new();
            let mut changes = Vec::new();
            for item in &patch.files {
                portable_path(&item.path)?;
                let path = &item.path;
                if !paths.insert(path.as_str()) || item.before == item.after {
                    return Err(invalid(format!("invalid or duplicate patch path '{path}'")));
                }
                ensure_stage_lock(self, path)?;
                let tracked = staged.get(path);
                if !patch_mode(&item.mode)
                    || tracked.is_some_and(|entry| {
                        entry.mode != item.mode || entry.hydration != item.hydration
                    })
                {
                    return Err(invalid(format!(
                        "patch target has unsupported mode at '{path}'"
                    )));
                }
                let current = self.checked_file(path)?;
                let bytes = match fs::symlink_metadata(&current) {
                    Ok(metadata)
                        if metadata.is_file()
                            && metadata.len() <= TEXT_LIMIT as u64
                            && file_mode::mode(&metadata)? == item.mode =>
                    {
                        Some(fs::read(&current)?)
                    }
                    Ok(metadata) if metadata.is_dir() && item.before.is_none() => None,
                    Ok(_) => return Err(invalid(format!("invalid patch target '{path}'"))),
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                        ) =>
                    {
                        None
                    }
                    Err(error) => return Err(error.into()),
                };
                let indexed = tracked
                    .map(|entry| self.get_artifact(&entry.artifact_id))
                    .transpose()?
                    .map(|art| art.content_hash);
                if indexed != item.before || bytes.as_deref().map(Hash::of_bytes) != item.before {
                    return Err(invalid(format!("stale patch context at '{path}'")));
                }
                let before = bytes.as_deref().unwrap_or_default();
                ensure_text(path, before)?;
                let diff = diffy::Patch::from_bytes(item.diff.as_bytes())
                    .map_err(|error| invalid(error.to_string()))?;
                let after = diffy::apply_bytes(before, &diff)
                    .map_err(|error| invalid(error.to_string()))?;
                ensure_text(path, &after)?;
                let entry = if let Some(expected) = item.after {
                    if Hash::of_bytes(&after) != expected {
                        return Err(invalid(format!("patch result hash mismatch at '{path}'")));
                    }
                    let artifact_id = self.ingest_locked_bytes(path, &after)?.artifact_id;
                    Some(TreeEntry {
                        path: path.clone(),
                        artifact_id,
                        mode: item.mode.clone(),
                        hydration: item.hydration,
                    })
                } else {
                    if !after.is_empty() {
                        return Err(invalid(format!(
                            "deleted patch result is nonempty at '{path}'"
                        )));
                    }
                    None
                };
                changes.push((path, entry));
            }
            for (path, entry) in changes.iter().filter(|(_, entry)| entry.is_none()) {
                work.prepare(path, entry.as_ref(), true, false)?;
            }
            for (path, entry) in changes.iter().filter(|(_, entry)| entry.is_some()) {
                work.prepare(path, entry.as_ref(), staged.contains_key(*path), false)?;
            }
            work.apply()?;
            for (path, entry) in changes {
                if entry.is_none() && !head.contains_key(path) {
                    self.index.delete_staging(path)?;
                } else {
                    self.stage_entry_op(path, entry.as_ref(), head.contains_key(path))?;
                }
                match entry {
                    Some(entry) => self.refresh_stat(&entry, true)?,
                    None => self.index.delete_working_stat(path)?,
                }
            }
            Ok(paths.into_iter().map(str::to_owned).collect())
        })
    }
}

fn patch_mode(mode: &str) -> bool {
    matches!(mode, file_mode::REGULAR | file_mode::EXECUTABLE)
}
