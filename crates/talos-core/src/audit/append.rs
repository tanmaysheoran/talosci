use super::*;

use chrono::Utc;
use rusqlite::params;

impl AuditLedger {
    pub fn append(&self, ev: &NewAuditEvent) -> Result<AuditEventRecord> {
        self.append_event(ev, None)?.ok_or_else(|| {
            crate::error::TalosError::InvalidOperation("audit event was not appended".into())
        })
    }

    pub(crate) fn append_reference_receipt(&self, id: &str, ev: &NewAuditEvent) -> Result<()> {
        self.append_event(ev, Some(id))?;
        Ok(())
    }

    fn append_event(
        &self,
        ev: &NewAuditEvent,
        outbox_id: Option<&str>,
    ) -> Result<Option<AuditEventRecord>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        if let Some(id) = outbox_id {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM reference_receipts WHERE outbox_id = ?1)",
                [id],
                |row| row.get(0),
            )?;
            if exists {
                return Ok(None);
            }
        }
        let timestamp = Utc::now().to_rfc3339();
        let prev_hash: String = tx
            .query_row(
                "SELECT event_hash FROM audit_events ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_else(|| GENESIS_HASH.to_string());

        let event_hash = compute_event_hash(
            &prev_hash,
            &timestamp,
            &ev.event_kind,
            &ev.actor_type,
            &ev.actor_id,
            &ev.snapshot_id,
            &ev.derivation_id,
            &ev.derivation_key,
            &ev.stage,
            &ev.solver_digest,
            ev.atr_units,
            ev.cpu_core_hours,
            ev.wall_seconds,
            ev.mesh_cells,
            &ev.compute_json,
            &ev.gate_json,
        );

        tx.execute(
            "INSERT INTO audit_events (
                timestamp, event_kind, actor_type, actor_id,
                snapshot_id, derivation_id, derivation_key, stage, solver_digest,
                atr_units, cpu_core_hours, wall_seconds, mesh_cells,
                compute_json, gate_json, prev_hash, event_hash
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                timestamp,
                ev.event_kind,
                ev.actor_type,
                ev.actor_id,
                ev.snapshot_id,
                ev.derivation_id,
                ev.derivation_key,
                ev.stage,
                ev.solver_digest,
                ev.atr_units,
                ev.cpu_core_hours,
                ev.wall_seconds,
                ev.mesh_cells as i64,
                ev.compute_json,
                ev.gate_json,
                prev_hash,
                event_hash,
            ],
        )?;
        let seq = tx.last_insert_rowid();
        if let Some(id) = outbox_id {
            tx.execute(
                "INSERT INTO reference_receipts (outbox_id, audit_seq) VALUES (?1, ?2)",
                params![id, seq],
            )?;
        }
        tx.commit()?;

        Ok(Some(AuditEventRecord {
            seq,
            timestamp,
            event_kind: ev.event_kind.clone(),
            actor_type: ev.actor_type.clone(),
            actor_id: ev.actor_id.clone(),
            snapshot_id: ev.snapshot_id.clone(),
            derivation_id: ev.derivation_id.clone(),
            derivation_key: ev.derivation_key.clone(),
            stage: ev.stage.clone(),
            solver_digest: ev.solver_digest.clone(),
            atr_units: ev.atr_units,
            cpu_core_hours: ev.cpu_core_hours,
            wall_seconds: ev.wall_seconds,
            mesh_cells: ev.mesh_cells,
            compute_json: ev.compute_json.clone(),
            gate_json: ev.gate_json.clone(),
            prev_hash,
            event_hash,
        }))
    }
}
