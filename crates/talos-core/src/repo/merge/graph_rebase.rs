use super::*;
use serde_json::{json, Value};

const GRAPH: &str = "GRAPH_REBASE";
const BRANCH: &str = "REBASE_BRANCH";

#[derive(Serialize, Deserialize)]
struct GraphRebase {
    version: u32,
    original_head: Hash,
    original_branch: Option<String>,
    branch: Option<String>,
    tip: Hash,
    onto: Hash,
    expected: Hash,
    steps: Vec<Hash>,
    position: usize,
    phase: Phase,
    mapped: BTreeMap<Hash, Hash>,
    lazy: Vec<String>,
    sparse: Vec<String>,
    #[serde(default)]
    merge_parent_position: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
enum Phase {
    Checkout,
    Apply,
    Conflict,
}

fn invalid(reason: &str) -> TalosError {
    TalosError::InvalidOperation(reason.into())
}

impl TalosRepo {
    fn graph_order(&self, upstream: Hash, tip: Hash) -> Result<Vec<Hash>> {
        if self.find_lca(upstream, tip)?.is_none() {
            return Err(invalid("unrelated histories"));
        }
        let excluded = self.ancestor_distances(upstream)?;
        let mut stack = vec![(tip, false)];
        let mut seen = HashSet::new();
        let mut order = Vec::new();
        while let Some((id, visited)) = stack.pop() {
            if visited {
                order.push(id);
            } else if !excluded.contains_key(&id) && seen.insert(id) {
                let snapshot: Snapshot = self.objects.get(&id)?;
                stack.push((id, true));
                stack.extend(snapshot.parents.into_iter().rev().map(|p| (p, false)));
            }
        }
        Ok(order)
    }

    pub fn start_graph_rebase(
        &self,
        upstream: &str,
        onto: Option<&str>,
        selected_branch: Option<&str>,
    ) -> Result<Value> {
        self.transition(|_| {
            self.require_idle()?;
            let status = self.require_clean()?;
            let original_head = status
                .head_snapshot
                .ok_or_else(|| invalid("rebase requires HEAD"))?;
            let branch = selected_branch
                .map(str::to_owned)
                .or_else(|| status.branch.clone());
            let tip = if let Some(branch) = &branch {
                self.ensure_branch_available(branch)?;
                self.index
                    .get_ref(&format!("refs/heads/{branch}"))?
                    .ok_or_else(|| TalosError::RefNotFound(branch.clone()))?
            } else {
                original_head
            };
            let upstream_id = self.resolve_rev(upstream)?;
            let onto = self.resolve_rev(onto.unwrap_or(upstream))?;
            let steps = self.graph_order(upstream_id, tip)?;
            let branches: BTreeSet<_> = status.branch.iter().chain(branch.iter()).collect();
            if !branches.is_empty() {
                atomic_write(
                    &self.talos_dir.join(BRANCH),
                    &serde_json::to_vec(&branches)?,
                )?;
            }
            self.save_graph(&GraphRebase {
                version: 1,
                original_head,
                original_branch: status.branch,
                branch,
                tip,
                onto,
                expected: original_head,
                steps,
                position: 0,
                phase: Phase::Checkout,
                mapped: BTreeMap::new(),
                lazy: status.lazy_unhydrated,
                sparse: status.sparse_excluded,
                merge_parent_position: 0,
            })?;
            atomic_write(&self.talos_dir.join("SEQUENCER"), b"rebase --rebase-merges")
        })?;
        self.resume_graph("continue")
    }

    fn save_graph(&self, state: &GraphRebase) -> Result<()> {
        atomic_write(&self.talos_dir.join(GRAPH), &serde_json::to_vec(state)?)
    }

    fn clear_graph(&self) -> Result<()> {
        fs::remove_file(self.talos_dir.join(GRAPH))?;
        if self.talos_dir.join(BRANCH).try_exists()? {
            fs::remove_file(self.talos_dir.join(BRANCH))?;
        }
        fs::remove_file(self.talos_dir.join("SEQUENCER"))?;
        Ok(())
    }

    pub(in crate::repo) fn graph_pending(&self) -> Result<bool> {
        Ok(self.talos_dir.join(GRAPH).try_exists()?)
    }

    pub(super) fn resume_graph(&self, action: &str) -> Result<Value> {
        loop {
            let report = self.transition(|work| self.advance_graph(work, action))?;
            if report["status"] != "ready" {
                return Ok(report);
            }
        }
    }

    fn advance_graph(&self, work: &mut Workspace, action: &str) -> Result<Value> {
        let mut state: GraphRebase =
            serde_json::from_slice(&fs::read(self.talos_dir.join(GRAPH))?)?;
        if state.version != 1 {
            return Err(invalid("unknown graph rebase state version"));
        }
        if self.read_head()?.1 != Some(state.expected) {
            return Err(invalid("HEAD changed during merge-preserving rebase"));
        }
        if let Some(branch) = &state.branch {
            if self.index.get_ref(&format!("refs/heads/{branch}"))? != Some(state.tip) {
                return Err(invalid("branch changed during merge-preserving rebase"));
            }
        }
        if let Some(branch) = state
            .original_branch
            .as_ref()
            .filter(|_| state.original_branch != state.branch)
        {
            if self.index.get_ref(&format!("refs/heads/{branch}"))? != Some(state.original_head) {
                return Err(invalid(
                    "original checkout branch changed during merge-preserving rebase",
                ));
            }
        }
        let lazy = !state.lazy.is_empty();
        if action == "abort" {
            if let Some(op) = self.index.active_mesh_operation()? {
                self.check_mesh_abort(&op)?;
                self.index.delete_mesh_operation(&op.operation_id)?;
            }
            self.replace_tree_selected(
                work,
                &self.entries(Some(state.original_head))?,
                true,
                |entry| !state.lazy.contains(&entry.path) && !state.sparse.contains(&entry.path),
            )?;
            self.publish_head(
                state.original_branch.as_deref(),
                state.original_head,
                "rebase_abort",
            )?;
            self.clear_graph()?;
            return Ok(json!({"status":"aborted","snapshot_id":state.original_head}));
        }
        if action != "continue" {
            return Err(invalid(
                "merge-preserving rebase supports continue and abort",
            ));
        }
        let Some(original) = state.steps.get(state.position).copied() else {
            let tip = state.mapped.get(&state.tip).copied().unwrap_or(state.onto);
            self.require_clean()?;
            if state.expected != tip {
                self.replace_tree(work, &self.entries(Some(tip))?, lazy, false)?;
            }
            self.publish_head(state.branch.as_deref(), tip, "rebase_finish")?;
            self.clear_graph()?;
            return Ok(json!({"status":"complete","snapshot_id":tip}));
        };
        let mut snapshot: Snapshot = self.objects.get(&original)?;
        let original_parent = snapshot.parents.first().copied();
        let mut mapped_parents = Vec::new();
        for parent in &snapshot.parents {
            let mapped = state.mapped.get(parent).copied().unwrap_or(state.onto);
            mapped_parents.push(
                if mapped_parents.contains(&mapped) && !state.mapped.contains_key(parent) {
                    *parent
                } else {
                    mapped
                },
            );
        }
        if mapped_parents.is_empty() {
            mapped_parents.push(state.onto);
        }
        if state.phase == Phase::Checkout {
            self.require_clean()?;
            let checkout = if snapshot.parents.len() > 1 {
                original
            } else {
                mapped_parents[0]
            };
            if state.expected != checkout {
                self.replace_tree(work, &self.entries(Some(checkout))?, lazy, false)?;
            }
            self.publish_head(None, checkout, "rebase_parent")?;
            state.expected = checkout;
            state.phase = Phase::Apply;
        } else {
            let merge = snapshot.parents.len() > 1;
            if state.phase == Phase::Conflict {
                self.apply_ready_mesh_operation(work)?;
            }
            let status = self.status()?;
            if !status.conflicts.is_empty() {
                return Err(invalid("resolve pending conflicts before continuing"));
            }
            if !status.modified.is_empty() || !status.deleted.is_empty() {
                return Err(invalid(
                    "stage or restore working-tree edits before continuing the rebase",
                ));
            }
            if state.phase == Phase::Apply {
                let (before, after) = if merge {
                    let position = state.merge_parent_position;
                    (
                        Some(snapshot.parents[position]),
                        Some(mapped_parents[position]),
                    )
                } else {
                    (original_parent, Some(original))
                };
                let outcome = self.apply_delta_with_mesh(
                    work,
                    crate::repo::merge::polymesh::orchestrate::DeltaContext {
                        kind: "graph-rebase",
                        strategy: "default",
                        source_rev: &original.to_hex(),
                        target_ref: None,
                        expected_target: Some(state.expected),
                        source_ref: None,
                        expected_source: after,
                        base_snapshot: before,
                        ours_snapshot: Some(state.expected),
                        theirs_snapshot: after,
                        base_evidence_json: "{}".into(),
                        lazy: state.lazy.clone(),
                        sparse: state.sparse.clone(),
                        squash: false,
                        actor: self.effective_author(),
                        allow_persist_pending: true,
                    },
                )?;
                if !outcome.conflicts.is_empty() || outcome.pending_mesh.is_some() {
                    state.phase = Phase::Conflict;
                    self.save_graph(&state)?;
                    return Ok(json!({
                        "status": "conflict",
                        "conflicts": outcome.conflicts,
                        "mesh_merge": outcome.pending_mesh,
                        "snapshot_id": state.expected
                    }));
                }
            }
            if let Some(op) = self.index.active_mesh_operation()? {
                let final_entries = self.staged_entries()?;
                self.verify_mesh_ready_for_commit(&final_entries)?;
                self.index.delete_mesh_operation(&op.operation_id)?;
            }
            if merge && state.merge_parent_position + 1 < snapshot.parents.len() {
                state.merge_parent_position += 1;
                state.phase = Phase::Apply;
                self.save_graph(&state)?;
                return Ok(json!({"status":"ready","snapshot_id":state.expected}));
            }
            snapshot.parents = mapped_parents;
            state.expected = self.rewrite(original, snapshot, "rebase", &[])?;
            state.mapped.insert(original, state.expected);
            state.position += 1;
            state.phase = Phase::Checkout;
            state.merge_parent_position = 0;
        }
        self.save_graph(&state)?;
        Ok(json!({"status":"ready","snapshot_id":state.expected}))
    }
}
