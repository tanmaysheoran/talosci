use super::*;
use crate::repo::workspace::sparse_file::decode_prepared_file;

impl Workspace<'_> {
    pub(in crate::repo) fn content(&mut self, artifact_id: &Hash) -> Result<(Hash, u64)> {
        if let Some(known) = self.contents.get(artifact_id) {
            return Ok(*known);
        }
        let artifact = self.repo.get_artifact(artifact_id)?;
        let content = (artifact.content_hash, artifact.size_bytes);
        self.contents.insert(*artifact_id, content);
        Ok(content)
    }

    fn required_original(
        &mut self,
        rel: &str,
        path: &Path,
        current: &TreeEntry,
    ) -> Result<Option<Hash>> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => meta,
            _ => return Ok(None),
        };
        let mode = file_mode::mode(&meta)?;
        if mode != current.mode {
            return Ok(None);
        }
        let Some(stat) = self.repo.index.get_working_stat(rel)?.filter(|stat| {
            stat.hydrated
                && stat.artifact_id == current.artifact_id
                && stat.size_bytes == meta.len()
                && stat.mtime_ns == file_mtime_ns(&meta)
        }) else {
            return Ok(None);
        };
        let trusted = self
            .content(&current.artifact_id)
            .is_ok_and(|content| content == (stat.content_hash, stat.size_bytes));
        Ok(trusted.then(|| file_mode::fingerprint(stat.content_hash, mode)))
    }

    fn inspect_target(&self, rel: &str, path: &Path, has_target: bool) -> Result<Option<Hash>> {
        if let Some(prefix) = blocking_file_prefix(&self.repo.root, rel)? {
            if has_target && self.planned_removals.contains(&prefix) {
                return Ok(None);
            }
            return Err(TalosError::InvalidOperation(format!(
                "path collision at {rel}"
            )));
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() || meta.is_symlink() => {
                let mode = file_mode::mode(&meta)?;
                Ok(Some(file_mode::fingerprint(
                    file_mode::content_hash(path, mode)?,
                    mode,
                )))
            }
            Ok(meta) if meta.is_dir() && has_target => {
                for entry in walkdir::WalkDir::new(path) {
                    let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
                    if entry.file_type().is_file() || entry.file_type().is_symlink() {
                        let sub = self
                            .repo
                            .normalize_rel_path(&entry.path().to_string_lossy())?;
                        if !self.planned_removals.contains(&sub) {
                            return Err(TalosError::InvalidOperation(format!(
                                "path collision at {rel}"
                            )));
                        }
                    }
                }
                Ok(None)
            }
            Ok(_) => Err(TalosError::InvalidOperation(format!(
                "unsafe workspace path {}",
                path.display()
            ))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn stage_change(
        &mut self,
        rel: &str,
        after: Option<Hash>,
        current: Option<&TreeEntry>,
        tracked: bool,
        discard: bool,
        write_prepared: impl FnOnce(&Path, &mut PolyMeshDecoder) -> Result<()>,
    ) -> Result<()> {
        let repo = self.repo;
        let path = repo.checked_leaf(rel)?;
        let required = match current.filter(|_| tracked && !discard) {
            Some(entry) => self
                .required_original(rel, &path, entry)?
                .filter(|hash| Some(*hash) != after),
            None => None,
        };
        let before = match required {
            Some(hash) => Some(hash),
            None => self.inspect_target(rel, &path, after.is_some())?,
        };
        if before.is_some() && !tracked {
            return Err(TalosError::InvalidOperation(format!(
                "untracked file would be overwritten: {rel}"
            )));
        }
        if before == after {
            return Ok(());
        }
        if let Some(lock) = repo.index.get_lock(rel)? {
            if !repo.owns_lock(&lock.owner) {
                return Err(TalosError::PathLocked {
                    path: rel.into(),
                    owner: lock.owner,
                    branch: lock.branch,
                });
            }
        }
        if !discard && before.is_some() && required.is_none() {
            let mode = file_mode::mode(&fs::symlink_metadata(&path)?)?;
            let expected = repo
                .index
                .get_working_stat(rel)?
                .filter(|w| w.hydrated)
                .map(|w| file_mode::fingerprint(w.content_hash, mode));
            if expected != before {
                return Err(TalosError::InvalidOperation(format!(
                    "local edits at {rel}"
                )));
            }
        }
        if after.is_some() {
            let next = self.dir.join(format!("new-{}", self.journal.changes.len()));
            write_prepared(&next, &mut self.decoder)?;
            if !fs::symlink_metadata(&next)?.is_symlink() {
                File::open(&next)?.sync_all()?;
            }
        } else if before.is_some() {
            self.planned_removals.insert(rel.into());
        }
        self.journal.changes.push(Change {
            path: rel.into(),
            before,
            after,
        });
        Ok(())
    }

    pub(in crate::repo) fn prepare(
        &mut self,
        rel: &str,
        target: Option<&TreeEntry>,
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        self.prepare_replacing(rel, target, None, tracked, discard)
    }

    pub(in crate::repo) fn prepare_replacing(
        &mut self,
        rel: &str,
        target: Option<&TreeEntry>,
        current: Option<&TreeEntry>,
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        let repo = self.repo;
        let hash = target
            .map(|entry| self.content(&entry.artifact_id).map(|(hash, _)| hash))
            .transpose()?;
        let mode = target.map_or(file_mode::REGULAR, |entry| entry.mode.as_str());
        if !matches!(
            mode,
            file_mode::REGULAR | file_mode::EXECUTABLE | file_mode::LINK
        ) {
            return Err(TalosError::InvalidOperation(format!(
                "unsupported tree mode {mode} at {rel}"
            )));
        }
        let link = target
            .filter(|_| mode == file_mode::LINK)
            .map(|entry| repo.read_artifact_bytes(&entry.artifact_id))
            .transpose()?;
        if let Some(bytes) = &link {
            repo.validate_link(rel, bytes)?;
        }
        let after = hash.map(|hash| file_mode::fingerprint(hash, mode));
        let changed = current.filter(|current| {
            target.is_none_or(|target| {
                target.artifact_id != current.artifact_id || target.mode != current.mode
            })
        });
        self.stage_change(rel, after, changed, tracked, discard, |next, decoder| {
            if let Some(bytes) = &link {
                return file_mode::create_link(next, bytes);
            }
            let layout = repo.load_layout(&hash.unwrap())?;
            decode_prepared_file(&layout, &repo.chunks, next, decoder)?;
            if mode == file_mode::EXECUTABLE {
                file_mode::set_executable(next)?;
            }
            Ok(())
        })
    }

    pub(in crate::repo) fn prepare_bytes(
        &mut self,
        rel: &str,
        bytes: &[u8],
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        self.prepare_mode_bytes(rel, bytes, file_mode::REGULAR, tracked, discard)
    }

    pub(in crate::repo) fn prepare_mode_bytes(
        &mut self,
        rel: &str,
        bytes: &[u8],
        mode: &str,
        tracked: bool,
        discard: bool,
    ) -> Result<()> {
        let after = Some(file_mode::fingerprint(Hash::of_bytes(bytes), mode));
        self.stage_change(rel, after, None, tracked, discard, |next, _| {
            fs::write(next, bytes)?;
            if mode == file_mode::EXECUTABLE {
                file_mode::set_executable(next)?;
            }
            Ok(())
        })
    }
}
