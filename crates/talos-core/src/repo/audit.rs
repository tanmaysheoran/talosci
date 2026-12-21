use super::*;

impl TalosRepo {
    pub fn audit_verify(&self) -> Result<AuditVerifyReport> {
        self.audit.verify()
    }

    pub fn audit_summary(
        &self,
        actor_type: Option<&str>,
        limit: usize,
    ) -> Result<AuditSummaryReport> {
        self.audit.summary(actor_type, limit)
    }

    pub fn record_push(
        &self,
        actor_id: &str,
        branch: &str,
        old_tip: Option<&str>,
        new_tip: &str,
    ) -> Result<()> {
        self.audit.append(&NewAuditEvent {
            event_kind: "remote_push".into(),
            actor_type: "human".into(),
            actor_id: actor_id.into(),
            snapshot_id: new_tip.into(),
            derivation_id: String::new(),
            derivation_key: String::new(),
            stage: "push".into(),
            solver_digest: String::new(),
            atr_units: 0.0,
            cpu_core_hours: 0.0,
            wall_seconds: 0.0,
            mesh_cells: 0,
            compute_json: serde_json::json!({
                "branch": branch,
                "old_tip": old_tip,
                "new_tip": new_tip,
            })
            .to_string(),
            gate_json: "{}".into(),
        })?;
        Ok(())
    }

    pub fn record_run(
        &self,
        actor_type: &str,
        actor_id: &str,
        snapshot_id: &str,
        summary: &str,
    ) -> Result<()> {
        self.audit.append(&NewAuditEvent {
            event_kind: "pipeline_run".into(),
            actor_type: actor_type.into(),
            actor_id: actor_id.into(),
            snapshot_id: snapshot_id.into(),
            derivation_id: String::new(),
            derivation_key: String::new(),
            stage: "run".into(),
            solver_digest: String::new(),
            atr_units: 0.0,
            cpu_core_hours: 0.0,
            wall_seconds: 0.0,
            mesh_cells: 0,
            compute_json: summary.into(),
            gate_json: "{}".into(),
        })?;
        Ok(())
    }
}
