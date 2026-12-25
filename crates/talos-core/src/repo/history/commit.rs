use super::*;
use crate::cas::durability::{checkpoint, Event};

impl TalosRepo {
    pub fn commit(
        &self,
        message: &str,
        author: Option<&str>,
        actor_type: ActorType,
        derivations: Vec<Hash>,
        gate_summary: Option<GateSummary>,
        tags: Vec<String>,
    ) -> Result<Hash> {
        self.transition(|_| {
            if self.talos_dir.join("SEQUENCER").try_exists()? {
                if self.graph_pending()? {
                    return Err(TalosError::InvalidOperation(
                        "continue or abort the pending merge-preserving rebase".into(),
                    ));
                }
                let mut state = self.read_sequence()?;
                if state.phase != "edit" {
                    return Err(TalosError::InvalidOperation(
                        "continue or abort the pending history operation".into(),
                    ));
                }
                let id = self.commit_staged(
                    message,
                    author,
                    actor_type,
                    derivations,
                    gate_summary,
                    tags,
                )?;
                state.expected = id;
                self.save_sequence(&state)?;
                return Ok(id);
            }
            self.commit_staged(message, author, actor_type, derivations, gate_summary, tags)
        })
    }

    pub(in crate::repo) fn commit_staged(
        &self,
        message: &str,
        author: Option<&str>,
        actor_type: ActorType,
        derivations: Vec<Hash>,
        gate_summary: Option<GateSummary>,
        tags: Vec<String>,
    ) -> Result<Hash> {
        let conflicts = self.index.list_conflicts()?;
        if !conflicts.is_empty() {
            let paths: Vec<_> = conflicts.into_iter().map(|c| c.path).collect();
            return Err(TalosError::MergeConflict(paths.join(", ")));
        }

        let staged = self.index.list_staging()?;
        let merge_head_path = self.talos_dir.join(MERGE_HEAD_FILE);
        let merge_parent = if merge_head_path.exists() {
            let s = fs::read_to_string(&merge_head_path)?;
            Some(Hash::from_hex(s.trim())?)
        } else {
            None
        };

        if staged.is_empty() && derivations.is_empty() && merge_parent.is_none() {
            return Err(TalosError::InvalidOperation(
                "nothing staged to commit (run `talos add <paths>` first)".into(),
            ));
        }

        let (_, head_snap_opt) = self.read_head()?;
        let entries = self.overlay(head_snap_opt, staged)?;
        let (retire_mesh_op, carried_derivs) = self.verify_mesh_ready_for_commit(&entries)?;
        let mut all_derivations = derivations;
        for did in carried_derivs {
            if !all_derivations.contains(&did) {
                all_derivations.push(did);
            }
        }
        let tree = Tree::new(entries.into_values().collect());
        let tree_id = self.objects.put(&tree)?;

        let mut parents = Vec::new();
        if let Some(p) = head_snap_opt {
            parents.push(p);
        }
        if let Some(mp) = merge_parent {
            if !parents.contains(&mp) {
                parents.push(mp);
            }
        }

        let author = author
            .map(str::to_string)
            .unwrap_or_else(|| self.effective_author());
        let snap = Snapshot {
            obj_type: "snapshot".to_string(),
            parents,
            tree_id,
            derivations: all_derivations,
            gate_summary: gate_summary.unwrap_or_default(),
            timestamp: self.author_timestamp(&author),
            author,
            actor_type,
            message: message.to_string(),
            tags: tags.clone(),
        };
        let mut unique = HashSet::new();
        for tag in &tags {
            super::validate_ref_name(tag)?;
            if !unique.insert(tag) || self.index.get_ref(&format!("refs/tags/{tag}"))?.is_some() {
                return Err(TalosError::RefAlreadyExists(tag.clone()));
            }
        }
        let snap_id = self.write_snapshot(
            &snap,
            if merge_parent.is_some() {
                "merge"
            } else {
                "commit"
            },
        )?;
        for tag in &tags {
            self.index.create_tag(tag, &snap_id, &snap.author, None)?;
        }
        let state = self.talos_dir.join("MERGE_STATE");
        if state.try_exists()? {
            fs::remove_file(state)?;
        }

        if merge_head_path.exists() {
            fs::remove_file(&merge_head_path)?;
        }
        if let Some(op_id) = retire_mesh_op {
            self.index.delete_mesh_operation(&op_id)?;
        }

        Ok(snap_id)
    }

    pub(in crate::repo) fn write_snapshot(&self, snap: &Snapshot, operation: &str) -> Result<Hash> {
        let snap_id = self.objects.put(snap)?;
        self.confirm_snapshot(&snap_id, Scope::Local)?;
        self.run_validators(&snap_id, snap, operation)?;
        self.index.insert_snapshot(&snap_id, snap)?;
        checkpoint(Event::SnapshotIndexed, &self.objects.object_path(&snap_id))?;

        let gate_json = serde_json::to_string(&snap.gate_summary).unwrap_or_else(|_| "{}".into());
        let _ = self.audit.append(&NewAuditEvent {
            event_kind: "snapshot".into(),
            actor_type: snap.actor_type.as_str().into(),
            actor_id: snap.author.clone(),
            snapshot_id: snap_id.to_hex(),
            derivation_id: String::new(),
            derivation_key: String::new(),
            stage: operation.into(),
            solver_digest: String::new(),
            atr_units: 0.0,
            cpu_core_hours: 0.0,
            wall_seconds: 0.0,
            mesh_cells: 0,
            compute_json: serde_json::json!({
                "derivations_attached": snap.derivations.len(),
                "message": snap.message,
            })
            .to_string(),
            gate_json,
        })?;

        self.index.clear_staging()?;
        self.publish_confirmed_head(self.read_head()?.0.as_deref(), snap_id, operation)
    }
}
