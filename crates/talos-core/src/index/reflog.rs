use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::SqliteIndex;
use crate::{cas::Hash, error::Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflogEntry {
    pub id: i64,
    pub reference: String,
    pub old_snapshot: Option<Hash>,
    pub new_snapshot: Option<Hash>,
    pub actor: String,
    pub timestamp: String,
    pub operation: String,
    pub reason: String,
}

impl SqliteIndex {
    pub fn record_head(
        &self,
        old: Option<Hash>,
        new: Option<Hash>,
        actor: &str,
        operation: &str,
        reason: &str,
    ) -> Result<()> {
        if old.is_none() && new.is_none() {
            return Ok(());
        }
        self.atomic_ref_change(|conn| {
            insert_reflog(
                conn,
                &self.head_reflog_reference(),
                old,
                new,
                actor,
                operation,
                reason,
            )
        })
    }

    pub fn record_recovery(
        &self,
        reference: &str,
        old: Option<Hash>,
        new: Hash,
        actor: &str,
        operation: &str,
        reason: &str,
    ) -> Result<()> {
        self.atomic_ref_change(|conn| {
            insert_reflog(conn, reference, old, Some(new), actor, operation, reason)
        })
    }

    pub fn list_reflog(&self, reference: Option<&str>) -> Result<Vec<ReflogEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT id, reference, old_snapshot, new_snapshot, actor, timestamp, operation, reason
             FROM reflog WHERE ?1 IS NULL OR reference = ?1 ORDER BY id DESC",
        )?;
        let rows = statement.query_map([reference], read_row)?;
        rows.map(|row| decode_row(row?)).collect()
    }

    pub fn reflog_entry(&self, reference: &str, ordinal: i64) -> Result<Option<ReflogEntry>> {
        let row = self.conn.query_row(
            "SELECT id, reference, old_snapshot, new_snapshot, actor, timestamp, operation, reason
             FROM reflog WHERE reference = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2",
            params![reference, ordinal],
            read_row,
        ).optional()?;
        row.map(decode_row).transpose()
    }

    pub(crate) fn pending_ref_audit(&self) -> Result<Vec<(String, ReflogEntry)>> {
        let mut statement = self.conn.prepare(
            "SELECT r.id, r.reference, r.old_snapshot, r.new_snapshot,
                    r.actor, r.timestamp, r.operation, r.reason, p.id
             FROM pending_audit_events p JOIN reflog r ON r.id = p.reflog_id ORDER BY r.id",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(8)?, read_row(row)?)))?;
        rows.map(|row| {
            let (key, movement) = row?;
            Ok((key, decode_row(movement)?))
        })
        .collect()
    }

    pub(crate) fn finish_ref_audit(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pending_audit_events WHERE id = ?1", [id])?;
        Ok(())
    }
}

pub(super) fn insert_reflog(
    conn: &Connection,
    reference: &str,
    old_snapshot: Option<Hash>,
    new_snapshot: Option<Hash>,
    actor: &str,
    operation: &str,
    reason: &str,
) -> Result<()> {
    let timestamp = Utc::now();
    conn.execute(
        "INSERT INTO reflog (reference, old_snapshot, new_snapshot, actor, timestamp, operation, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![reference, old_snapshot.map(|h| h.to_hex()), new_snapshot.map(|h| h.to_hex()),
            actor, timestamp.to_rfc3339(), operation, reason],
    )?;
    conn.execute(
        "INSERT INTO pending_audit_events (reflog_id) VALUES (?1)",
        [conn.last_insert_rowid()],
    )?;
    for snapshot in [old_snapshot, new_snapshot].into_iter().flatten() {
        conn.execute(
            "INSERT INTO gc_retention (snapshot_id, changed_at) VALUES (?1, ?2)
             ON CONFLICT(snapshot_id) DO UPDATE SET changed_at = max(changed_at, excluded.changed_at)",
            params![snapshot.to_hex(), timestamp.timestamp_millis()],
        )?;
    }
    Ok(())
}

type ReflogRow = (
    i64,
    String,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
    String,
);

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReflogRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

fn decode_row(
    (id, reference, old, new, actor, timestamp, operation, reason): ReflogRow,
) -> Result<ReflogEntry> {
    Ok(ReflogEntry {
        id,
        reference,
        old_snapshot: old.as_deref().map(Hash::from_hex).transpose()?,
        new_snapshot: new.as_deref().map(Hash::from_hex).transpose()?,
        actor,
        timestamp,
        operation,
        reason,
    })
}
