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
    #[serde(default)]
    sparse: Vec<String>,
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
            let status = self.require_clean()?;
            let lazy = status.lazy_unhydrated;
            if !matches!(strategy, "default" | "ff-only" | "no-ff" | "squash") {
                return Err(TalosError::InvalidOperation(
                    "unknown merge strategy".into(),
                ));
            }
            let (branch_opt, _) = self.read_head()?;
            let ours = self.resolve_rev("HEAD")?;
            let theirs = self.resolve_rev(rev)?;
            let source_ref = {
                let candidates = if rev.starts_with("refs/") {
                    vec![rev.to_string()]
                } else {
                    vec![format!("refs/heads/{rev}"), format!("refs/remotes/{rev}")]
                };
                let mut matched = None;
                for candidate in candidates {
                    if self.index.get_ref(&candidate)? == Some(theirs) {
                        matched = Some(candidate);
                        break;
                    }
                }
                matched
            };
            let target_ref = branch_opt.as_ref().map(|b| format!("refs/heads/{b}"));
            let lca = self.find_lca(ours, theirs)?;
            if lca == Some(theirs) {
                return Ok(MergeReport::done("already_up_to_date", Some(ours), vec![]));
            }
            if lca == Some(ours) && matches!(strategy, "default" | "ff-only") {
                self.validate_snapshot(&theirs.to_hex(), "merge-fast-forward")?;
                self.replace_tree(work, &self.entries(Some(theirs))?, !lazy.is_empty(), false)?;
                self.publish_head(branch_opt.as_deref(), theirs, "merge")?;
                return Ok(MergeReport::done("fast_forward", Some(theirs), vec![]));
            }
            if strategy == "ff-only" {
                return Err(TalosError::InvalidOperation(
                    "merge requires a merge commit".into(),
                ));
            }
            let mesh_base = self.find_mesh_merge_base(ours, theirs)?;
            let (resolved_base, base_evidence_json) = match mesh_base {
                crate::repo::merge::polymesh::groups::MeshMergeBase::None => {
                    (lca, serde_json::json!({ "kind": "none" }).to_string())
                }
                crate::repo::merge::polymesh::groups::MeshMergeBase::Unique(id) => (
                    Some(id),
                    serde_json::json!({ "kind": "unique", "base": id }).to_string(),
                ),
                crate::repo::merge::polymesh::groups::MeshMergeBase::Equivalent {
                    chosen,
                    candidates,
                } => (
                    Some(chosen),
                    serde_json::json!({
                        "kind": "equivalent",
                        "chosen": chosen,
                        "candidates": candidates,
                    })
                    .to_string(),
                ),
                crate::repo::merge::polymesh::groups::MeshMergeBase::Ambiguous { candidates } => {
                    return Err(TalosError::MergeConflict(format!(
                        "ambiguous_merge_base: {} incomparable merge bases with differing polyMesh inventories",
                        candidates.len()
                    )));
                }
            };
            let squash = strategy == "squash";
            let outcome = self.apply_delta_with_mesh(
                work,
                crate::repo::merge::polymesh::orchestrate::DeltaContext {
                    kind: if squash { "squash" } else { "merge" },
                    strategy,
                    source_rev: rev,
                    target_ref,
                    expected_target: Some(ours),
                    source_ref,
                    expected_source: Some(theirs),
                    base_snapshot: resolved_base,
                    ours_snapshot: Some(ours),
                    theirs_snapshot: Some(theirs),
                    base_evidence_json,
                    lazy: lazy.clone(),
                    sparse: status.sparse_excluded.clone(),
                    squash,
                    actor: author
                        .map(str::to_string)
                        .unwrap_or_else(|| self.effective_author()),
                    allow_persist_pending: true,
                },
            )?;
            let merged_paths = outcome.merged_paths;
            let conflicts = outcome.conflicts;
            let has_pending_mesh = outcome.pending_mesh.is_some();
            if !squash {
                atomic_write(
                    &self.talos_dir.join(MERGE_HEAD_FILE),
                    theirs.to_hex().as_bytes(),
                )?;
            }
            if !conflicts.is_empty() || has_pending_mesh {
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
                    sparse: status.sparse_excluded,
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
                outcome.carried_derivations,
                None,
                vec![],
            )?;
            Ok(MergeReport::done("merged", Some(id), merged_paths))
        })
    }

    pub(in crate::repo) fn combine_entries(
        &self,
        path: &str,
        base: Option<&TreeEntry>,
        ours: Option<&TreeEntry>,
        theirs: Option<&TreeEntry>,
    ) -> Result<CombineOutcome> {
        let (Some(ours), Some(theirs)) = (ours, theirs) else {
            return Ok(CombineOutcome::Conflict("delete/modify".into(), None));
        };
        let base_mode = base.map(|e| e.mode.as_str());
        let mode = if ours.mode == theirs.mode || base_mode == Some(&theirs.mode) {
            &ours.mode
        } else if base_mode == Some(&ours.mode) {
            &theirs.mode
        } else {
            return Ok(CombineOutcome::Conflict("binary:mode".into(), None));
        };
        let base_id = base.map(|e| e.artifact_id);
        let mut result =
            if ours.artifact_id == theirs.artifact_id || base_id == Some(theirs.artifact_id) {
                CombineOutcome::Merged(ours.clone())
            } else if base_id == Some(ours.artifact_id) {
                CombineOutcome::Merged(theirs.clone())
            } else if [base_mode, Some(&ours.mode), Some(&theirs.mode)]
                .contains(&Some(workspace::file_mode::LINK))
            {
                CombineOutcome::Conflict("binary:symlink".into(), None)
            } else {
                self.combine(
                    path,
                    base_id,
                    Some(ours.artifact_id),
                    Some(theirs.artifact_id),
                )?
            };
        if let CombineOutcome::Merged(entry) = &mut result {
            entry.mode = mode.clone();
            entry.hydration = if base.is_some_and(|e| e.hydration == ours.hydration) {
                theirs.hydration
            } else {
                ours.hydration
            };
        }
        Ok(result)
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
        let custom = self.custom_merge(path, original.as_deref(), &a, &b)?;
        let bytes = if let Some(bytes) = custom {
            bytes
        } else if kind.is_structured_config()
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
        let artifact_id = self.ingest_locked_bytes(path, &bytes)?.artifact_id;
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
                    sparse: vec![],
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
                let had_mesh = self.abort_active_mesh_operation(work)?;
                if !had_mesh {
                    let old = self.entries(Some(head))?;
                    for path in &state.paths {
                        let entry = old
                            .get(path)
                            .filter(|_| !state.lazy.contains(path) && !state.sparse.contains(path));
                        work.prepare(path, entry, true, true)?;
                    }
                    work.apply()?;
                    for path in &state.paths {
                        self.index.delete_staging(path)?;
                        self.index.delete_conflict(path)?;
                        self.index.delete_working_stat(path)?;
                        if let Some(e) = old.get(path) {
                            self.refresh_stat(
                                e,
                                !state.lazy.contains(path) && !state.sparse.contains(path),
                            )?;
                        }
                    }
                }
                if pending.try_exists()? {
                    fs::remove_file(pending)?;
                }
            } else {
                let mut all_paths = state.paths.clone();
                let applied_mesh = self.apply_ready_mesh_operation(work)?;
                all_paths.extend(applied_mesh);
                all_paths.sort();
                all_paths.dedup();
                if !self.index.list_conflicts()?.is_empty() {
                    return Err(TalosError::MergeConflict(
                        "resolve pending conflicts first".into(),
                    ));
                }
                if !state.squash {
                    let id = self.commit_staged(
                        &format!("Merge {}", state.incoming),
                        None,
                        ActorType::Human,
                        vec![],
                        None,
                        vec![],
                    )?;
                    return Ok(MergeReport::done("merged", Some(id), all_paths));
                } else if let Some(op) = self.index.active_mesh_operation()? {
                    self.index.delete_mesh_operation(&op.operation_id)?;
                }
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
