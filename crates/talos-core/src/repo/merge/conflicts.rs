use super::*;

impl TalosRepo {
    pub(in crate::repo) fn is_binary_conflict(&self, conflict: &ConflictRecord) -> Result<bool> {
        if conflict.kind.starts_with("binary") {
            return Ok(true);
        }
        for id in [
            conflict.base_artifact_id,
            conflict.ours_artifact_id,
            conflict.theirs_artifact_id,
        ]
        .into_iter()
        .flatten()
        {
            if self.get_artifact(&id)?.kind.is_binary_non_mergeable() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn resolve(&self, raw_path: &str, side: &str) -> Result<()> {
        self.transition(|work| {
            let rel = self.normalize_rel_path(raw_path)?;
            if let Some(op) = self.index.active_mesh_operation()? {
                let meta: crate::repo::merge::polymesh::candidate::MeshOperationMetadata =
                    serde_json::from_str(&op.metadata_json)?;
                if meta.consumed_mesh_paths.iter().any(|p| p == &rel) {
                    return Err(TalosError::MergeConflict(format!(
                        "'{rel}' is part of a pending polyMesh group; use `talos resolve <polyMesh-dir> --region <id> --{side}` or `--whole-mesh --{side}`"
                    )));
                }
            }
            let conflict = self.index.get_conflict(&rel)?.ok_or_else(|| {
                TalosError::InvalidOperation(format!("no unresolved conflict at '{rel}'"))
            })?;
            let chosen = match side {
                "ours" => conflict.ours_artifact_id,
                "theirs" => conflict.theirs_artifact_id,
                "manual" if !self.is_binary_conflict(&conflict)? => {
                    self.stage_paths(std::slice::from_ref(&rel), &AddOptions::default())?;
                    return self.index.delete_conflict(&rel).map(|_| ());
                }
                _ => {
                    return Err(TalosError::InvalidOperation(
                        "choose ours, theirs or manual for text".into(),
                    ))
                }
            };
            let entry = match self.index.conflict_entries(&rel)? {
                Some((ours, theirs)) => {
                    if side == "ours" {
                        ours
                    } else {
                        theirs
                    }
                }
                None => chosen.map(|artifact_id| TreeEntry {
                    path: rel.clone(),
                    artifact_id,
                    mode: "0644".into(),
                    hydration: Hydration::Eager,
                }),
            };
            work.prepare(&rel, entry.as_ref(), true, true)?;
            work.apply()?;
            self.stage_entry(&rel, entry.as_ref())?;
            if let Some(e) = entry {
                self.refresh_stat(&e, true)?;
            } else {
                self.index.delete_working_stat(&rel)?;
            }
            self.index.delete_conflict(&rel)?;
            self.invalidate_mesh_inputs(&BTreeSet::from([rel]))
        })
    }
}
