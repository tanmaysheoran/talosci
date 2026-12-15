//! Tamper-evident BLAKE3 hash-chained FIA ATR Compute & Provenance Audit Ledger
//! (`.talos/audit/ledger.sqlite`, PLAN.md §2.4).
//!
//! Every `Derivation` and `Snapshot` committed to a Talos repository appends an immutable
//! hash-chained event row. `talos audit verify` walks the full ledger and detects any
//! out-of-band modification, deletion, or forgery.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::Result;

pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const DOMAIN_TAG: &[u8] = b"talos-audit-v1\0";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAuditEvent {
    pub event_kind: String, // "derivation" | "snapshot" | "remote_push" | "remote_pull"
    pub actor_type: String, // "human" | "ci" | "agent"
    pub actor_id: String,
    pub snapshot_id: String,
    pub derivation_id: String,
    pub derivation_key: String,
    pub stage: String,
    pub solver_digest: String,
    pub atr_units: f64,
    pub cpu_core_hours: f64,
    pub wall_seconds: f64,
    pub mesh_cells: u64,
    pub compute_json: String,
    pub gate_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEventRecord {
    pub seq: i64,
    pub timestamp: String,
    pub event_kind: String,
    pub actor_type: String,
    pub actor_id: String,
    pub snapshot_id: String,
    pub derivation_id: String,
    pub derivation_key: String,
    pub stage: String,
    pub solver_digest: String,
    pub atr_units: f64,
    pub cpu_core_hours: f64,
    pub wall_seconds: f64,
    pub mesh_cells: u64,
    pub compute_json: String,
    pub gate_json: String,
    pub prev_hash: String,
    pub event_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditVerifyReport {
    pub valid: bool,
    pub total_events: usize,
    pub head_hash: String,
    pub first_corrupt_seq: Option<i64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActorAuditTotals {
    pub events: usize,
    pub derivations: usize,
    pub snapshots: usize,
    pub atr_units: f64,
    pub cpu_core_hours: f64,
    pub wall_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditSummaryReport {
    pub verification: AuditVerifyReport,
    pub total_events: usize,
    pub total_atr_units: f64,
    pub total_cpu_core_hours: f64,
    pub total_wall_seconds: f64,
    pub by_actor: BTreeMap<String, ActorAuditTotals>,
    pub recent_events: Vec<AuditEventRecord>,
}

fn update_len_prefixed(hasher: &mut blake3::Hasher, s: &str) {
    let bytes = s.as_bytes();
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

#[allow(clippy::too_many_arguments)]
pub fn compute_event_hash(
    prev_hash: &str,
    timestamp: &str,
    event_kind: &str,
    actor_type: &str,
    actor_id: &str,
    snapshot_id: &str,
    derivation_id: &str,
    derivation_key: &str,
    stage: &str,
    solver_digest: &str,
    atr_units: f64,
    cpu_core_hours: f64,
    wall_seconds: f64,
    mesh_cells: u64,
    compute_json: &str,
    gate_json: &str,
) -> String {
    let mut h = blake3::Hasher::new();
    h.update(DOMAIN_TAG);
    update_len_prefixed(&mut h, prev_hash);
    update_len_prefixed(&mut h, timestamp);
    update_len_prefixed(&mut h, event_kind);
    update_len_prefixed(&mut h, actor_type);
    update_len_prefixed(&mut h, actor_id);
    update_len_prefixed(&mut h, snapshot_id);
    update_len_prefixed(&mut h, derivation_id);
    update_len_prefixed(&mut h, derivation_key);
    update_len_prefixed(&mut h, stage);
    update_len_prefixed(&mut h, solver_digest);
    h.update(&atr_units.to_bits().to_le_bytes());
    h.update(&cpu_core_hours.to_bits().to_le_bytes());
    h.update(&wall_seconds.to_bits().to_le_bytes());
    h.update(&mesh_cells.to_le_bytes());
    update_len_prefixed(&mut h, compute_json);
    update_len_prefixed(&mut h, gate_json);
    h.finalize().to_hex().to_string()
}

pub struct AuditLedger {
    conn: Connection,
}

impl AuditLedger {
    pub fn usage_by_actor(&self) -> Result<BTreeMap<String, f64>> {
        let mut statement = self.conn.prepare(
            "SELECT actor_id, SUM(atr_units) FROM audit_events WHERE atr_units > 0 GROUP BY actor_id",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS audit_events (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                event_kind TEXT NOT NULL,
                actor_type TEXT NOT NULL,
                actor_id TEXT NOT NULL,
                snapshot_id TEXT NOT NULL,
                derivation_id TEXT NOT NULL,
                derivation_key TEXT NOT NULL,
                stage TEXT NOT NULL,
                solver_digest TEXT NOT NULL,
                atr_units REAL NOT NULL,
                cpu_core_hours REAL NOT NULL,
                wall_seconds REAL NOT NULL,
                mesh_cells INTEGER NOT NULL,
                compute_json TEXT NOT NULL,
                gate_json TEXT NOT NULL,
                prev_hash TEXT NOT NULL,
                event_hash TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_audit_actor ON audit_events(actor_type);
            CREATE INDEX IF NOT EXISTS idx_audit_kind ON audit_events(event_kind);",
        )?;
        Ok(Self { conn })
    }

    pub fn append(&self, ev: &NewAuditEvent) -> Result<AuditEventRecord> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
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
        tx.commit()?;

        Ok(AuditEventRecord {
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
        })
    }

    pub fn verify(&self) -> Result<AuditVerifyReport> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, timestamp, event_kind, actor_type, actor_id,
                    snapshot_id, derivation_id, derivation_key, stage, solver_digest,
                    atr_units, cpu_core_hours, wall_seconds, mesh_cells,
                    compute_json, gate_json, prev_hash, event_hash
             FROM audit_events
             ORDER BY seq ASC",
        )?;

        let mut rows = stmt.query([])?;
        let mut expected_prev = GENESIS_HASH.to_string();
        let mut count = 0usize;

        while let Some(row) = rows.next()? {
            let rec = row_to_record(row)?;
            count += 1;

            if rec.prev_hash != expected_prev {
                let err_msg = format!(
                    "chain link broken at seq {}: expected prev_hash {}, found {}",
                    rec.seq,
                    &expected_prev[..12],
                    &rec.prev_hash[..rec.prev_hash.len().min(12)]
                );
                return Ok(AuditVerifyReport {
                    valid: false,
                    total_events: count,
                    head_hash: expected_prev,
                    first_corrupt_seq: Some(rec.seq),
                    error: Some(err_msg),
                });
            }

            let recomputed = compute_event_hash(
                &rec.prev_hash,
                &rec.timestamp,
                &rec.event_kind,
                &rec.actor_type,
                &rec.actor_id,
                &rec.snapshot_id,
                &rec.derivation_id,
                &rec.derivation_key,
                &rec.stage,
                &rec.solver_digest,
                rec.atr_units,
                rec.cpu_core_hours,
                rec.wall_seconds,
                rec.mesh_cells,
                &rec.compute_json,
                &rec.gate_json,
            );

            if rec.event_hash != recomputed {
                return Ok(AuditVerifyReport {
                    valid: false,
                    total_events: count,
                    head_hash: expected_prev,
                    first_corrupt_seq: Some(rec.seq),
                    error: Some(format!(
                        "payload hash mismatch at seq {}: stored {} != recomputed {}",
                        rec.seq,
                        &rec.event_hash[..rec.event_hash.len().min(12)],
                        &recomputed[..12]
                    )),
                });
            }

            expected_prev = rec.event_hash;
        }

        Ok(AuditVerifyReport {
            valid: true,
            total_events: count,
            head_hash: expected_prev,
            first_corrupt_seq: None,
            error: None,
        })
    }

    pub fn summary(&self, actor_type: Option<&str>, limit: usize) -> Result<AuditSummaryReport> {
        let verification = self.verify()?;
        let mut stmt = self.conn.prepare(
            "SELECT seq, timestamp, event_kind, actor_type, actor_id,
                    snapshot_id, derivation_id, derivation_key, stage, solver_digest,
                    atr_units, cpu_core_hours, wall_seconds, mesh_cells,
                    compute_json, gate_json, prev_hash, event_hash
             FROM audit_events
             ORDER BY seq DESC",
        )?;

        let mut rows = stmt.query([])?;
        let mut by_actor: BTreeMap<String, ActorAuditTotals> = BTreeMap::new();
        for key in ["human", "ci", "agent"] {
            by_actor.insert(key.to_string(), ActorAuditTotals::default());
        }

        let mut total_events = 0usize;
        let mut total_atr = 0.0f64;
        let mut total_cpu = 0.0f64;
        let mut total_wall = 0.0f64;
        let mut recent = Vec::new();

        while let Some(row) = rows.next()? {
            let rec = row_to_record(row)?;
            total_events += 1;
            total_atr += rec.atr_units;
            total_cpu += rec.cpu_core_hours;
            total_wall += rec.wall_seconds;

            let bucket = by_actor.entry(rec.actor_type.clone()).or_default();
            bucket.events += 1;
            if rec.event_kind == "derivation" {
                bucket.derivations += 1;
            } else if rec.event_kind == "snapshot" {
                bucket.snapshots += 1;
            }
            bucket.atr_units += rec.atr_units;
            bucket.cpu_core_hours += rec.cpu_core_hours;
            bucket.wall_seconds += rec.wall_seconds;

            let matches_filter = actor_type
                .map(|f| rec.actor_type.eq_ignore_ascii_case(f))
                .unwrap_or(true);
            if matches_filter && (limit == 0 || recent.len() < limit) {
                recent.push(rec);
            }
        }

        Ok(AuditSummaryReport {
            verification,
            total_events,
            total_atr_units: (total_atr * 1_000_000.0).round() / 1_000_000.0,
            total_cpu_core_hours: (total_cpu * 100_000_000.0).round() / 100_000_000.0,
            total_wall_seconds: (total_wall * 10_000.0).round() / 10_000.0,
            by_actor,
            recent_events: recent,
        })
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEventRecord> {
    Ok(AuditEventRecord {
        seq: row.get(0)?,
        timestamp: row.get(1)?,
        event_kind: row.get(2)?,
        actor_type: row.get(3)?,
        actor_id: row.get(4)?,
        snapshot_id: row.get(5)?,
        derivation_id: row.get(6)?,
        derivation_key: row.get(7)?,
        stage: row.get(8)?,
        solver_digest: row.get(9)?,
        atr_units: row.get(10)?,
        cpu_core_hours: row.get(11)?,
        wall_seconds: row.get(12)?,
        mesh_cells: row.get::<_, i64>(13)?.max(0) as u64,
        compute_json: row.get(14)?,
        gate_json: row.get(15)?,
        prev_hash: row.get(16)?,
        event_hash: row.get(17)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_event(actor_type: &str, atr: f64) -> NewAuditEvent {
        NewAuditEvent {
            event_kind: "derivation".into(),
            actor_type: actor_type.into(),
            actor_id: "test-runner".into(),
            snapshot_id: String::new(),
            derivation_id: "aa".repeat(32),
            derivation_key: "bb".repeat(32),
            stage: "aero".into(),
            solver_digest: "neuralfoil:v0.3.3".into(),
            atr_units: atr,
            cpu_core_hours: 0.001,
            wall_seconds: 0.25,
            mesh_cells: 12000,
            compute_json: format!(r#"{{"atr_units":{atr}}}"#),
            gate_json: "{}".into(),
        }
    }

    #[test]
    fn hash_chain_verifies_and_detects_tampering_and_deletion() {
        let tmp = TempDir::new().unwrap();
        let db = tmp.path().join("audit/ledger.sqlite");
        let ledger = AuditLedger::open(&db).unwrap();

        let e1 = ledger.append(&sample_event("human", 0.02)).unwrap();
        let e2 = ledger.append(&sample_event("agent", 0.05)).unwrap();
        let e3 = ledger.append(&sample_event("ci", 0.10)).unwrap();

        assert_eq!(e1.prev_hash, GENESIS_HASH);
        assert_eq!(e2.prev_hash, e1.event_hash);
        assert_eq!(e3.prev_hash, e2.event_hash);

        let v = ledger.verify().unwrap();
        assert!(v.valid);
        assert_eq!(v.total_events, 3);
        assert_eq!(v.head_hash, e3.event_hash);

        let sum = ledger.summary(None, 10).unwrap();
        assert!((sum.total_atr_units - 0.17).abs() < 1e-9);
        assert_eq!(sum.by_actor["agent"].derivations, 1);

        // Tamper with ATR units on row 2 directly in SQLite!
        {
            let raw = Connection::open(&db).unwrap();
            raw.execute(
                "UPDATE audit_events SET atr_units = 0.001 WHERE seq = 2",
                [],
            )
            .unwrap();
        }
        let v_tamper = ledger.verify().unwrap();
        assert!(!v_tamper.valid);
        assert_eq!(v_tamper.first_corrupt_seq, Some(2));
        assert!(v_tamper.error.unwrap().contains("payload hash mismatch"));

        // Restore row 2, then delete row 2 to test chain-link breakage detection!
        {
            let raw = Connection::open(&db).unwrap();
            raw.execute("DELETE FROM audit_events WHERE seq = 2", [])
                .unwrap();
        }
        let v_del = ledger.verify().unwrap();
        assert!(!v_del.valid);
        assert_eq!(v_del.first_corrupt_seq, Some(3));
        assert!(v_del.error.unwrap().contains("chain link broken"));
    }
}
