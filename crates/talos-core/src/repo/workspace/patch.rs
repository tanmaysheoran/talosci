use super::file_mode;
use super::*;
use diffy::{DiffOptions, Line};
use serde_json::{json, Value};

const TEXT_LIMIT: u64 = 8 * 1024 * 1024;

fn text(bytes: Vec<u8>) -> Result<String> {
    if !bytes.contains(&0) {
        if let Ok(s) = String::from_utf8(bytes) {
            return Ok(s);
        }
    }
    Err(TalosError::InvalidOperation(
        "cannot stage binary data as text".into(),
    ))
}

struct PatchInput {
    path: String,
    before: String,
    after: String,
    version: Hash,
    hydration: Hydration,
    mode: String,
}

impl PatchInput {
    fn select(&self, split: bool, selected: &[String]) -> Result<(Value, String)> {
        let diff = DiffOptions::new()
            .set_context_len(if split { 0 } else { 3 })
            .create_patch(&self.before, &self.after);
        let mut hunks = vec![];
        let mut next = String::new();
        let mut original = self.before.split_inclusive('\n');
        let mut offset = 0;
        let mut pending: HashSet<_> = selected.iter().collect();
        for h in diff.hunks() {
            let old = h.old_range();
            let start = old.start() - usize::from(!old.is_empty());
            let mut display = format!("@@ -{} +{} @@\n", old, h.new_range());
            let mut replacement = String::new();
            for line in h.lines() {
                let (marker, s) = match line {
                    Line::Context(s) => (' ', s),
                    Line::Delete(s) => ('-', s),
                    Line::Insert(s) => ('+', s),
                };
                if marker != '-' {
                    replacement.push_str(s);
                }
                display.push(marker);
                display.push_str(s);
                if !s.ends_with('\n') {
                    display.push_str("\n\\ No newline at end of file\n");
                }
            }
            let id = Hash::of_bytes(format!("{}:{display}", self.version).as_bytes()).to_hex();
            if pending.remove(&id) {
                next.extend(original.by_ref().take(start - offset));
                original.by_ref().take(old.len()).for_each(drop);
                next.push_str(&replacement);
                offset = start + old.len();
            }
            hunks.push(json!({"id":id,"patch":display}));
        }
        if !pending.is_empty() {
            return Err(TalosError::InvalidOperation(
                "file or index changed; rediscover hunks".into(),
            ));
        }
        next.extend(original);
        Ok((json!(hunks), next))
    }
}

impl TalosRepo {
    fn patch_input(&self, raw: &str) -> Result<PatchInput> {
        let path = self.normalize_rel_path(raw)?;
        let file = self.checked_file(&path)?;
        let entries = self.staged_entries()?;
        let entry = entries.get(&path);
        if entry.is_some_and(|e| e.mode == file_mode::LINK) {
            return Err(TalosError::InvalidOperation(
                "stage symbolic links whole".into(),
            ));
        }
        let mode = match entry {
            Some(e) => e.mode.clone(),
            None => file_mode::mode(&fs::symlink_metadata(&file)?)?.into(),
        };
        let art = entry
            .map(|e| self.get_artifact(&e.artifact_id))
            .transpose()?;
        if fs::metadata(&file)?.len() > TEXT_LIMIT
            || art.is_some_and(|a| a.kind.is_binary_non_mergeable() || a.size_bytes > TEXT_LIMIT)
        {
            return Err(TalosError::InvalidOperation(
                "partial staging needs a small text artifact".into(),
            ));
        }
        let bytes = fs::read(file)?;
        if ArtifactKind::classify(&path, &bytes).is_binary_non_mergeable() {
            return Err(TalosError::InvalidOperation(
                "stage engineering artifacts whole".into(),
            ));
        }
        let before = entry
            .map(|e| self.read_artifact_bytes(&e.artifact_id))
            .transpose()?
            .unwrap_or_default();
        let version = Hash::of_bytes(
            format!(
                "{path}:{mode}:{}:{}",
                Hash::of_bytes(&before),
                Hash::of_bytes(&bytes)
            )
            .as_bytes(),
        );
        Ok(PatchInput {
            path,
            before: text(before)?,
            after: text(bytes)?,
            version,
            hydration: entry.map_or(Hydration::Eager, |e| e.hydration),
            mode,
        })
    }

    pub fn hunks(&self, path: &str, split: bool) -> Result<Value> {
        Ok(self.patch_input(path)?.select(split, &[])?.0)
    }

    pub fn stage_hunks(&self, path: &str, selected: &[String], split: bool) -> Result<()> {
        self.transition(|_| {
            if selected.is_empty() {
                return Ok(());
            }
            let input = self.patch_input(path)?;
            let paths = BTreeSet::from([input.path.clone()]);
            self.guard_mesh_paths_on_stage(&paths)?;
            if let Some(lock) = self.index.get_lock(&input.path)? {
                if !self.owns_lock(&lock.owner)
                    || self.read_head()?.0.as_deref() != Some(&lock.branch)
                {
                    return Err(TalosError::PathLocked {
                        path: input.path,
                        branch: lock.branch,
                        owner: lock.owner,
                    });
                }
            }
            let (_, next) = input.select(split, selected)?;
            let report = self.ingest_locked_bytes(&input.path, next.as_bytes())?;
            let file = self.checked_file(&input.path)?;
            if hash_file(&file)? != Hash::of_bytes(input.after.as_bytes()) {
                return Err(TalosError::InvalidOperation("concurrent file edit".into()));
            }
            let head_entries = self.entries(self.read_head()?.1)?;
            if let Some(he) = head_entries.get(&input.path) {
                if he.artifact_id == report.artifact_id
                    && he.hydration == input.hydration
                    && he.mode == input.mode
                {
                    self.index.delete_staging(&input.path)?;
                    return self.invalidate_mesh_inputs(&paths);
                }
            }
            self.stage_entry_op(
                &input.path,
                Some(&TreeEntry {
                    path: input.path.clone(),
                    artifact_id: report.artifact_id,
                    mode: input.mode,
                    hydration: input.hydration,
                }),
                head_entries.contains_key(&input.path),
            )?;
            self.invalidate_mesh_inputs(&paths)
        })
    }

    pub fn compare(
        &self,
        a: Option<&str>,
        b: Option<&str>,
        staged: bool,
        paths: &[String],
        heatmap: bool,
    ) -> Result<Value> {
        if b.is_some() && (a.is_none() || staged) {
            return Err(TalosError::InvalidOperation("invalid comparison".into()));
        }
        let base = a.map(|rev| self.resolve_rev(rev)).transpose()?;
        let head = b.map(|rev| self.resolve_rev(rev)).transpose()?;
        let workspace = head.is_none() && !staged;
        let mut result = json!({
            "base_rev": a.unwrap_or(if staged { "HEAD" } else { "INDEX" }),
            "head_rev": b.unwrap_or(if staged { "INDEX" } else { "WORKTREE" }),
            "base_snapshot": base,
            "head_snapshot": head,
        });
        let right = match head {
            Some(id) => self.entries(Some(id))?,
            None => self.staged_entries()?,
        };
        let committed = match base {
            Some(id) => Some(self.entries(Some(id))?),
            None if staged => Some(self.entries(self.read_head()?.1)?),
            None => None,
        };
        let left = committed.as_ref().unwrap_or(&right);
        let filters = paths
            .iter()
            .filter_map(|p| {
                let trimmed = p.trim();
                (!trimmed.is_empty() && trimmed != "." && trimmed != "./")
                    .then(|| self.normalize_rel_path(trimmed))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut files = vec![];
        let mut removed = BTreeMap::<Hash, Vec<usize>>::new();
        let mut added = vec![];
        let mut insertions = 0;
        let mut deletions = 0;
        for path in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
            if !filters.is_empty()
                && !filters
                    .iter()
                    .any(|p| path == p || path.starts_with(&format!("{p}/")))
            {
                continue;
            }
            let old = left.get(path);
            let new = right.get(path);
            if !workspace && old == new {
                continue;
            }
            let prior = old.map(|e| self.get_artifact(&e.artifact_id)).transpose()?;
            let mut current = if old == new {
                prior.clone()
            } else {
                new.map(|e| self.get_artifact(&e.artifact_id)).transpose()?
            };
            let mut disk = None;
            let old_mode = old.map(|e| e.mode.as_str());
            let mut new_mode = new.map(|e| e.mode.as_str());
            if workspace && new.is_some() {
                let file = self.checked_leaf(path)?;
                if file_mode::present(&file)? {
                    let meta = fs::symlink_metadata(&file)?;
                    new_mode = Some(file_mode::mode(&meta)?);
                    let art = current.as_mut().unwrap();
                    art.content_hash = file_mode::content_hash(&file, new_mode.unwrap())?;
                    art.size_bytes = meta.len();
                    disk = Some(file);
                } else if !self
                    .index
                    .get_working_stat(path)?
                    .is_some_and(|s| !s.hydrated)
                {
                    current = None;
                    new_mode = None;
                }
            }
            let x = prior.as_ref().map(|a| a.content_hash);
            let y = current.as_ref().map(|a| a.content_hash);
            if x == y && old_mode == new_mode {
                continue;
            }
            let status = match (x, y) {
                (None, Some(id)) => {
                    added.push((id, files.len()));
                    "added"
                }
                (Some(id), None) => {
                    removed.entry(id).or_default().push(files.len());
                    "removed"
                }
                _ => "modified",
            };
            let kind = current.as_ref().or(prior.as_ref()).unwrap().kind;
            let mut file = json!({
                "path": path, "kind": kind, "status": status,
                "old_artifact_id": old.map(|e| e.artifact_id),
                "new_artifact_id": new.filter(|_| !workspace && current.is_some()).map(|e| e.artifact_id),
                "old_size_bytes": prior.as_ref().map(|a| a.size_bytes),
                "new_size_bytes": current.as_ref().map(|a| a.size_bytes),
                "old_mode": old_mode,
                "new_mode": new_mode,
            });
            if let Some(old) = prior.as_ref().filter(|_| new_mode != Some(file_mode::LINK)) {
                let geometry = match (&current, &disk) {
                    (Some(_), Some(disk_path)) => {
                        self.geometry_diff_workspace(path, old, disk_path, heatmap)?
                    }
                    (Some(new), None) => self.geometry_diff(old, new, heatmap)?,
                    _ => None,
                };
                if let Some(geometry) = geometry {
                    file["mesh_diff"] = json!(geometry);
                }
            }
            if !kind.is_binary_non_mergeable()
                && prior
                    .iter()
                    .chain(current.iter())
                    .all(|a| a.size_bytes <= TEXT_LIMIT)
            {
                let before = old
                    .map(|e| self.read_artifact_bytes(&e.artifact_id))
                    .transpose()?
                    .unwrap_or_default();
                let after = match (disk, new, current) {
                    (Some(p), _, _) if new_mode == Some(file_mode::LINK) => {
                        file_mode::link_bytes(&p)?
                    }
                    (Some(p), _, _) => fs::read(p)?,
                    (_, Some(e), Some(_)) => self.read_artifact_bytes(&e.artifact_id)?,
                    _ => vec![],
                };
                if kind.is_structured_config()
                    || path.ends_with(".json")
                    || path.ends_with(".yaml")
                    || path.ends_with(".yml")
                {
                    if let (Ok(a), Ok(b)) = (
                        parse_structured_bytes(&before),
                        parse_structured_bytes(&after),
                    ) {
                        file["param_diffs"] = json!(diff_structured_values(&a, &b));
                    }
                }
                if let (Ok(a), Ok(b)) = (text(before), text(after)) {
                    let patch = DiffOptions::new()
                        .set_original_filename(format!("a/{path}"))
                        .set_modified_filename(format!("b/{path}"))
                        .create_patch(&a, &b);
                    let (mut plus, mut minus) = (0, 0);
                    for line in patch.hunks().iter().flat_map(|h| h.lines()) {
                        match line {
                            Line::Delete(_) => minus += 1,
                            Line::Insert(_) => plus += 1,
                            _ => (),
                        }
                    }
                    file["insertions"] = json!(plus);
                    file["deletions"] = json!(minus);
                    file["patch"] = json!(patch.to_string());
                    insertions += plus;
                    deletions += minus;
                }
            }
            files.push(file);
        }
        for (id, new) in added {
            if let Some(old) = removed.get_mut(&id).and_then(Vec::pop) {
                insertions -= files[new]["insertions"].as_i64().unwrap_or_default() as i32;
                deletions -= files[old]["deletions"].as_i64().unwrap_or_default() as i32;
                files[new]["old_path"] = files[old]["path"].take();
                files[new]["old_artifact_id"] = files[old]["old_artifact_id"].take();
                files[new]["old_size_bytes"] = files[old]["old_size_bytes"].take();
                files[new]["status"] = json!("renamed");
                files[new]["patch"] = Value::Null;
                files[new]["insertions"] = json!(0);
                files[old] = Value::Null;
            }
        }
        files.retain(|f| !f.is_null());
        result["stat"] = json!({"files":files.len(),"insertions":insertions,"deletions":deletions});
        result["files"] = Value::Array(files);
        Ok(result)
    }
}
