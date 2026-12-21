use super::*;
use crate::index::ReflogEntry;

impl TalosRepo {
    /// Read reference history in reverse transaction order.
    pub fn reflog(&self, reference: Option<&str>, all: bool) -> Result<Vec<ReflogEntry>> {
        if all {
            return self.index.list_reflog(None);
        }
        let reference = self.reflog_reference(reference.unwrap_or("HEAD"))?;
        self.index.list_reflog(Some(&reference))
    }

    pub(super) fn reflog_reference(&self, name: &str) -> Result<String> {
        if name == "HEAD" {
            return Ok(self.index.head_reflog_reference());
        }
        if name.starts_with("refs/") {
            return Ok(name.to_string());
        }
        for category in ["heads", "tags", "remotes"] {
            let reference = format!("refs/{category}/{name}");
            if self.index.get_ref(&reference)?.is_some()
                || self.index.reflog_entry(&reference, 0)?.is_some()
            {
                return Ok(reference);
            }
        }
        Ok(format!("refs/heads/{name}"))
    }

    pub(in crate::repo) fn flush_pending_ref_audit(&self) -> Result<()> {
        for (id, entry) in self.index.pending_ref_audit()? {
            let snapshot = entry.new_snapshot.or(entry.old_snapshot);
            let compute_json = serde_json::to_string(&entry)?;
            self.audit.append_reference_receipt(
                &id,
                &NewAuditEvent {
                    event_kind: "reference_update".into(),
                    actor_type: "human".into(),
                    actor_id: entry.actor,
                    snapshot_id: snapshot.map(|id| id.to_hex()).unwrap_or_default(),
                    derivation_id: String::new(),
                    derivation_key: String::new(),
                    stage: entry.operation,
                    solver_digest: String::new(),
                    atr_units: 0.0,
                    cpu_core_hours: 0.0,
                    wall_seconds: 0.0,
                    mesh_cells: 0,
                    compute_json,
                    gate_json: "{}".into(),
                },
            )?;
            self.index.finish_ref_audit(&id)?;
        }
        Ok(())
    }
}
