use super::*;
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone)]
struct Step {
    action: String,
    revision: Hash,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(in crate::repo) struct Sequence {
    kind: String,
    branch: Option<String>,
    original: Hash,
    pub(in crate::repo) expected: Hash,
    pub(in crate::repo) phase: String,
    position: usize,
    mainline: Option<usize>,
    no_commit: bool,
    #[serde(default)]
    has_picked: bool,
    #[serde(default)]
    lazy: Vec<String>,
}

fn invalid(reason: &str) -> TalosError {
    TalosError::InvalidOperation(reason.into())
}

impl TalosRepo {
    pub(in crate::repo) fn read_sequence(&self) -> Result<Sequence> {
        if !self.talos_dir.join("SEQUENCER").try_exists()? {
            return Err(invalid("no pending operation"));
        }
        let data: String = self.index.connection().query_row(
            &self
                .index
                .local_sql("SELECT state FROM {operations} WHERE id=1"),
            [],
            |row| row.get(0),
        )?;
        let state: Sequence = serde_json::from_str(&data)?;
        if self.read_head()? != (state.branch.clone(), Some(state.expected)) {
            return Err(invalid("branch moved during replay"));
        }
        Ok(state)
    }

    pub(in crate::repo) fn save_sequence(&self, state: &Sequence) -> Result<()> {
        self.index.connection().execute(
            &self
                .index
                .local_sql("INSERT OR REPLACE INTO {operations} VALUES(1,?,?)"),
            [&state.kind, &serde_json::to_string(state)?],
        )?;
        atomic_write(&self.talos_dir.join("SEQUENCER"), state.kind.as_bytes())
    }

    fn clear_sequence(&self) -> Result<()> {
        self.index.connection().execute_batch(
            &self
                .index
                .local_sql("DELETE FROM {operations}; DELETE FROM {operation_steps};"),
        )?;
        fs::remove_file(self.talos_dir.join("SEQUENCER"))?;
        Ok(())
    }

    pub fn start_sequence(
        &self,
        kind: &str,
        instructions: &str,
        onto: Option<&str>,
        no_commit: bool,
        mainline: Option<usize>,
        range: Option<(String, Option<String>)>,
    ) -> Result<Value> {
        let steps: Vec<Step> = serde_json::from_str(instructions)?;
        if !matches!(kind, "rebase" | "revert" | "cherry-pick")
            || (kind == "rebase") != onto.is_some()
            || (kind == "rebase") != range.is_some()
            || (kind == "rebase" && no_commit)
            || (kind != "rebase" && steps.is_empty())
        {
            return Err(invalid("invalid replay request"));
        }
        self.transition(|work| {
            self.require_idle()?;
            let lazy = self.require_clean()?.lazy_unhydrated;
            let (mut branch, mut head) = self.read_head()?;
            if let Some((upstream, selected)) = range {
                if let Some(name) = selected {
                    head = self.index.get_ref(&format!("refs/heads/{name}"))?;
                    branch = Some(name);
                }
                let tip = head.ok_or_else(|| invalid("specify an existing local branch"))?;
                let expected = self.rebase_range(&upstream, &tip.to_hex())?;
                let planned = steps.iter().map(|s| s.revision).collect::<HashSet<_>>();
                if expected.len() != planned.len()
                    || expected.iter().any(|id| !planned.contains(id))
                {
                    return Err(invalid(
                        "include every revision once, using drop to omit a revision",
                    ));
                }
            }
            let original = head.ok_or_else(|| invalid("replay requires an existing snapshot"))?;
            let mut seen = HashSet::new();
            let mut picked = false;
            for (i, step) in steps.iter().enumerate() {
                let snap: Snapshot = self.objects.get(&step.revision)?;
                if !seen.insert(step.revision) || (step.action != "pick" && kind != "rebase") {
                    return Err(invalid("duplicate or incompatible replay instruction"));
                }
                if snap.parents.len() > 1
                    && (kind == "rebase"
                        || mainline.is_none_or(|n| n == 0 || n > snap.parents.len()))
                {
                    return Err(invalid(
                        "select a mainline parent to replay a merge outside rebase",
                    ));
                }
                match step.action.as_str() {
                    "drop" => (),
                    "reword" if step.message.as_deref().unwrap_or("").trim().is_empty() => {
                        return Err(invalid("reword requires a message"));
                    }
                    "pick" | "reword" | "edit" => picked = true,
                    "squash" | "fixup" if picked => (),
                    _ => return Err(invalid("invalid action or missing previous pick")),
                }
                self.index.connection().execute(
                    &self
                        .index
                        .local_sql("INSERT INTO {operation_steps} VALUES(?,?)"),
                    rusqlite::params![i, serde_json::to_string(step)?],
                )?;
            }
            let expected = if let Some(rev) = onto {
                let id = self.resolve_rev(rev)?;
                self.replace_tree(work, &self.entries(Some(id))?, !lazy.is_empty(), false)?;
                self.publish_head(branch.as_deref(), id, "rebase_start")?
            } else {
                original
            };
            self.save_sequence(&Sequence {
                kind: kind.into(),
                branch,
                original,
                expected,
                phase: "ready".into(),
                position: 0,
                mainline,
                no_commit,
                has_picked: false,
                lazy,
            })
        })?;
        self.resume_sequence(kind, "continue")
    }

    pub fn resume_sequence(&self, kind: &str, command: &str) -> Result<Value> {
        if self.graph_pending()? {
            if kind != "rebase" {
                return Err(invalid("another operation is pending"));
            }
            return self.resume_graph(command);
        }
        let mut action = command;
        loop {
            let report = self.transition(|work| self.advance(work, kind, action))?;
            if report["status"] != "ready" {
                return Ok(report);
            }
            action = "continue";
        }
    }

    fn advance(&self, work: &mut Workspace, kind: &str, action: &str) -> Result<Value> {
        use rusqlite::OptionalExtension;
        let mut state = self.read_sequence()?;
        if state.kind != kind {
            return Err(invalid("another operation is pending"));
        }
        if action == "abort" {
            if let Some(op) = self.index.active_mesh_operation()? {
                self.check_mesh_abort(&op)?;
                self.index.delete_mesh_operation(&op.operation_id)?;
            }
            self.replace_tree(
                work,
                &self.entries(Some(state.original))?,
                !state.lazy.is_empty(),
                true,
            )?;
            self.publish_head(state.branch.as_deref(), state.original, "abort")?;
            self.clear_sequence()?;
            return Ok(json!({"status":"aborted","snapshot_id":state.original}));
        }
        let instruction: Option<String> = self
            .index
            .connection()
            .query_row(
                &self
                    .index
                    .local_sql("SELECT instruction FROM {operation_steps} WHERE position=?"),
                [state.position],
                |r| r.get(0),
            )
            .optional()?;
        let Some(instruction) = instruction else {
            self.clear_sequence()?;
            return Ok(json!({"status":"complete","snapshot_id":state.expected}));
        };
        let step: Step = serde_json::from_str(&instruction)?;
        let mut phase = "ready";
        if action == "skip" {
            if state.phase != "conflict" || state.no_commit {
                return Err(invalid("skip requires a conflicted commit"));
            }
            if let Some(op) = self.index.active_mesh_operation()? {
                self.check_mesh_abort(&op)?;
                self.index.delete_mesh_operation(&op.operation_id)?;
            }
            self.replace_tree(
                work,
                &self.entries(Some(state.expected))?,
                !state.lazy.is_empty(),
                true,
            )?;
        } else if action != "continue" {
            return Err(invalid("unknown replay command"));
        } else if state.phase == "edit" {
            self.require_clean()?;
        } else if step.action != "drop" {
            if matches!(step.action.as_str(), "squash" | "fixup") && !state.has_picked {
                return Err(invalid(
                    "cannot squash or fixup without a previous replayed snapshot",
                ));
            }
            let mut snap: Snapshot = self.objects.get(&step.revision)?;
            if state.phase != "conflict" {
                if !state.no_commit {
                    self.require_clean()?;
                }
                let parent = if snap.parents.len() > 1 {
                    snap.parents.get(state.mainline.unwrap() - 1)
                } else {
                    snap.parents.first()
                }
                .copied();
                let (base, incoming) = if kind == "revert" {
                    (Some(step.revision), parent)
                } else {
                    (parent, Some(step.revision))
                };
                let outcome = self.apply_delta_with_mesh(
                    work,
                    crate::repo::merge::polymesh::orchestrate::DeltaContext {
                        kind,
                        strategy: "default",
                        source_rev: &step.revision.to_hex(),
                        target_ref: state.branch.as_ref().map(|b| format!("refs/heads/{b}")),
                        expected_target: Some(state.expected),
                        source_ref: None,
                        expected_source: incoming,
                        base_snapshot: base,
                        ours_snapshot: Some(state.expected),
                        theirs_snapshot: incoming,
                        base_evidence_json: "{}".into(),
                        lazy: state.lazy.clone(),
                        sparse: Vec::new(),
                        squash: false,
                        actor: self.effective_author(),
                        allow_persist_pending: true,
                    },
                )?;
                if !outcome.conflicts.is_empty() || outcome.pending_mesh.is_some() {
                    state.phase = "conflict".into();
                    self.save_sequence(&state)?;
                    return Ok(json!({
                        "status": "conflict",
                        "conflicts": outcome.conflicts,
                        "mesh_merge": outcome.pending_mesh,
                        "snapshot_id": state.expected
                    }));
                }
            } else {
                self.apply_ready_mesh_operation(work)?;
            }
            if !self.index.list_conflicts()?.is_empty() {
                return Err(invalid("resolve pending conflicts before continuing"));
            }
            if let Some(op) = self.index.active_mesh_operation()? {
                let final_entries = self.staged_entries()?;
                let (retire, _) = self.verify_mesh_ready_for_commit(&final_entries)?;
                if let Some(op_id) = retire {
                    self.index.delete_mesh_operation(&op_id)?;
                } else {
                    self.index.delete_mesh_operation(&op.operation_id)?;
                }
            }
            if !state.no_commit {
                snap.parents = vec![state.expected];
                if kind == "revert" {
                    let tree = Tree::new(self.staged_entries()?.into_values().collect());
                    snap.tree_id = self.objects.put(&tree)?;
                    snap.derivations.clear();
                    snap.gate_summary = GateSummary::default();
                    snap.tags.clear();
                    snap.message = format!(
                        "Revert \"{}\"\n\nThis reverts snapshot {}.",
                        snap.message, step.revision
                    );
                    snap.author = self.effective_author();
                    snap.actor_type = ActorType::Human;
                    snap.timestamp = self.author_timestamp(&snap.author);
                    state.expected = self.write_snapshot(&snap, "revert")?;
                } else if matches!(step.action.as_str(), "squash" | "fixup") {
                    let previous_id = state.expected;
                    let mut previous: Snapshot = self.objects.get(&previous_id)?;
                    previous.message = if let Some(message) = step.message {
                        message
                    } else if step.action == "squash" {
                        format!("{}\n\n{}", previous.message, snap.message)
                    } else {
                        previous.message
                    };
                    let mut originals = self.rewrite_originals(previous_id)?;
                    if originals.is_empty() {
                        originals.push(previous_id);
                    }
                    let primary = originals.remove(0);
                    originals.push(step.revision);
                    state.expected = self.rewrite(primary, previous, kind, &originals)?;
                } else {
                    if let Some(message) = step.message {
                        snap.message = message;
                    }
                    state.expected = self.rewrite(step.revision, snap, kind, &[])?;
                    state.has_picked = true;
                    if step.action == "edit" {
                        phase = "edit";
                    }
                }
            }
        }
        if phase != "edit" {
            state.position += 1;
        }
        state.phase = phase.into();
        self.save_sequence(&state)?;
        Ok(json!({"status":phase,"snapshot_id":state.expected}))
    }
}
