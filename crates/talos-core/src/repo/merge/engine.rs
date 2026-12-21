use super::*;

pub(in crate::repo) enum CombineOutcome {
    Merged(TreeEntry),
    Conflict(String, Option<Vec<u8>>),
}

#[derive(Serialize, Deserialize)]
struct MergeState {
    head: Hash,
    incoming: Hash,
    paths: Vec<String>,
    lazy: Vec<String>,
    squash: bool,
}

impl TalosRepo {
    pub fn merge(&self, branch_or_rev: &str, author: Option<&str>) -> Result<MergeReport> {
        self.merge_strategy(branch_or_rev, author, "default")
    }

    pub fn merge_strategy(
        &self,
        rev: &str,
        author: Option<&str>,
        strategy: &str,
    ) -> Result<MergeReport> {
        self.transition(|work| {
            self.require_idle()?;
            let lazy = self.require_clean()?.lazy_unhydrated;
            if !matches!(strategy, "default" | "ff-only" | "no-ff" | "squash") {
                return Err(TalosError::InvalidOperation(
                    "unknown merge strategy".into(),
                ));
            }
            let ours = self.resolve_rev("HEAD")?;
            let theirs = self.resolve_rev(rev)?;
            let lca = self.find_lca(ours, theirs)?;
            if lca == Some(theirs) {
                return Ok(MergeReport::done("already_up_to_date", Some(ours), vec![]));
            }
            if lca == Some(ours) && matches!(strategy, "default" | "ff-only") {
                self.replace_tree(work, &self.entries(Some(theirs))?, !lazy.is_empty(), false)?;
                self.publish_head(self.read_head()?.0.as_deref(), theirs, "merge")?;
                return Ok(MergeReport::done("fast_forward", Some(theirs), vec![]));
            }
            if strategy == "ff-only" {
                return Err(TalosError::InvalidOperation(
                    "merge requires a merge commit".into(),
                ));
            }
            let (merged_paths, conflicts) = self.apply_delta(work, lca, Some(theirs))?;
            let squash = strategy == "squash";
            if !squash {
                atomic_write(
                    &self.talos_dir.join(MERGE_HEAD_FILE),
                    theirs.to_hex().as_bytes(),
                )?;
            }
            if !conflicts.is_empty() {
                let paths = merged_paths
                    .iter()
                    .cloned()
                    .chain(conflicts.iter().map(|c| c.path.clone()))
                    .collect();
                let state = MergeState {
                    head: ours,
                    incoming: theirs,
                    paths,
                    lazy,
                    squash,
                };
                atomic_write(
                    &self.talos_dir.join("MERGE_STATE"),
                    &serde_json::to_vec(&state)?,
                )?;
                return Ok(MergeReport {
                    status: "conflict".into(),
                    snapshot_id: None,
                    merged_paths,
                    conflicts,
                });
            }
            if squash {
                return Ok(MergeReport::done("squashed", None, merged_paths));
            }
            let id = self.commit_staged(
                &format!("Merge '{rev}'"),
                author,
                ActorType::Human,
                vec![],
                None,
                vec![],
            )?;
            Ok(MergeReport::done("merged", Some(id), merged_paths))
        })
    }

    pub(in crate::repo) fn apply_delta(
        &self,
        work: &mut Workspace,
        base: Option<Hash>,
        incoming: Option<Hash>,
    ) -> Result<(Vec<String>, Vec<ConflictRecord>)> {
        let base = self.entries(base)?;
        let ours = self.staged_entries()?;
        let theirs = self.entries(incoming)?;
        let mut changes = BTreeMap::new();
        let mut conflicts = Vec::new();
        for path in base.keys().chain(theirs.keys()).collect::<BTreeSet<_>>() {
            let b = base.get(path).map(|e| e.artifact_id);
            let o = ours.get(path).map(|e| e.artifact_id);
            let t = theirs.get(path).map(|e| e.artifact_id);
            if o == t || b == t {
                continue;
            }
            let entry = if b == o {
                theirs.get(path).cloned()
            } else {
                match self.combine(path, b, o, t)? {
                    CombineOutcome::Merged(entry) => Some(entry),
                    CombineOutcome::Conflict(kind, marked) => {
                        if let Some(bytes) = marked {
                            work.prepare_bytes(path, &bytes, o.is_some(), false)?;
                        }
                        let conflict = ConflictRecord {
                            path: path.clone(),
                            base_artifact_id: b,
                            ours_artifact_id: o,
                            theirs_artifact_id: t,
                            kind,
                        };
                        self.index.upsert_conflict(&conflict)?;
                        conflicts.push(conflict);
                        continue;
                    }
                }
            };
            work.prepare(
                path,
                entry.as_ref().map(|e| e.artifact_id),
                o.is_some(),
                false,
            )?;
            changes.insert(path.clone(), entry);
        }
        work.apply()?;
        for (path, entry) in &changes {
            self.stage_entry(path, entry.as_ref())?;
            match entry {
                Some(e) => self.refresh_stat(e, true)?,
                None => self.index.delete_working_stat(path)?,
            }
        }
        Ok((changes.into_keys().collect(), conflicts))
    }

    pub(in crate::repo) fn combine(
        &self,
        path: &str,
        base: Option<Hash>,
        ours: Option<Hash>,
        theirs: Option<Hash>,
    ) -> Result<CombineOutcome> {
        let (Some(o), Some(t)) = (ours, theirs) else {
            return Ok(CombineOutcome::Conflict("delete/modify".into(), None));
        };
        let kind = self.get_artifact(&o)?.kind;
        if kind.is_binary_non_mergeable() || self.get_artifact(&t)?.kind.is_binary_non_mergeable() {
            return Ok(CombineOutcome::Conflict(
                format!("binary:{}", kind.as_str()),
                None,
            ));
        }
        let a = self.read_artifact_bytes(&o)?;
        let b = self.read_artifact_bytes(&t)?;
        let original = base.map(|id| self.read_artifact_bytes(&id)).transpose()?;
        let bytes = if kind.is_structured_config()
            || [".yaml", ".yml", ".json"]
                .iter()
                .any(|ext| path.ends_with(ext))
        {
            let values = (
                parse_structured_bytes(original.as_deref().unwrap_or(b"{}")),
                parse_structured_bytes(&a),
                parse_structured_bytes(&b),
            );
            let (Ok(v), Ok(x), Ok(y)) = values else {
                return Ok(CombineOutcome::Conflict(
                    "invalid structured data".into(),
                    None,
                ));
            };
            match merge_structured_3way(&v, &x, &y) {
                StructuredMergeOutcome::Merged(value) => {
                    serialize_structured_for_path(path, &value)?
                }
                StructuredMergeOutcome::Conflict { conflicting_keys } => {
                    return Ok(CombineOutcome::Conflict(
                        format!("yaml_keys:{}", conflicting_keys.join(",")),
                        None,
                    ))
                }
            }
        } else {
            let original = original.unwrap_or_default();
            if [&original, &a, &b]
                .iter()
                .any(|s| s.contains(&0) || std::str::from_utf8(s).is_err())
            {
                return Ok(CombineOutcome::Conflict("binary".into(), None));
            }
            match diffy::merge_bytes(&original, &a, &b) {
                Ok(bytes) => bytes,
                Err(marked) => {
                    return Ok(CombineOutcome::Conflict(
                        "text:overlap".into(),
                        Some(marked),
                    ))
                }
            }
        };
        let artifact_id = self.ingest_bytes(path, &bytes)?.artifact_id;
        Ok(CombineOutcome::Merged(TreeEntry {
            path: path.into(),
            artifact_id,
            mode: "0644".into(),
            hydration: Hydration::Eager,
        }))
    }

    pub fn finish_merge(&self, abort: bool) -> Result<MergeReport> {
        self.transition(|work| {
            let state_path = self.talos_dir.join("MERGE_STATE");
            let pending = self.talos_dir.join(MERGE_HEAD_FILE);
            let head = self.resolve_rev("HEAD")?;
            let state: MergeState = if state_path.try_exists()? {
                serde_json::from_slice(&fs::read(&state_path)?)?
            } else if pending.try_exists()? {
                let paths = self
                    .index
                    .list_staging()?
                    .into_iter()
                    .map(|s| s.path)
                    .chain(self.index.list_conflicts()?.into_iter().map(|c| c.path))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                MergeState {
                    head,
                    incoming: Hash::from_hex(fs::read_to_string(&pending)?.trim())?,
                    paths,
                    lazy: vec![],
                    squash: false,
                }
            } else {
                return Err(TalosError::InvalidOperation("no merge in progress".into()));
            };
            if head != state.head
                || (!state.squash
                    && fs::read_to_string(&pending)?.trim() != state.incoming.to_hex())
            {
                return Err(TalosError::InvalidOperation(
                    "merge references changed".into(),
                ));
            }
            if abort {
                let old = self.entries(Some(head))?;
                for path in &state.paths {
                    let id = old
                        .get(path)
                        .filter(|_| !state.lazy.contains(path))
                        .map(|e| e.artifact_id);
                    work.prepare(path, id, true, true)?;
                }
                work.apply()?;
                for path in &state.paths {
                    self.index.delete_staging(path)?;
                    self.index.delete_conflict(path)?;
                    self.index.delete_working_stat(path)?;
                    if let Some(e) = old.get(path) {
                        self.refresh_stat(e, !state.lazy.contains(path))?;
                    }
                }
                if pending.try_exists()? {
                    fs::remove_file(pending)?;
                }
            } else if !self.index.list_conflicts()?.is_empty() {
                return Err(TalosError::MergeConflict(
                    "resolve pending conflicts first".into(),
                ));
            } else if !state.squash {
                let id = self.commit_staged(
                    &format!("Merge {}", state.incoming),
                    None,
                    ActorType::Human,
                    vec![],
                    None,
                    vec![],
                )?;
                return Ok(MergeReport::done("merged", Some(id), state.paths));
            }
            if state_path.try_exists()? {
                fs::remove_file(state_path)?;
            }
            Ok(MergeReport::done(
                if abort { "aborted" } else { "squashed" },
                Some(head),
                state.paths,
            ))
        })
    }
}

impl MergeReport {
    fn done(status: &str, snapshot_id: Option<Hash>, merged_paths: Vec<String>) -> Self {
        Self {
            status: status.into(),
            snapshot_id,
            merged_paths,
            conflicts: vec![],
        }
    }
}
