use super::SqliteIndex;
use crate::{cas::Hash, error::Result, objects::Snapshot};
use rusqlite::{params, Connection};

impl SqliteIndex {
    /// Record a snapshot and its ordered parents as one change.
    ///
    /// The caller must already have stored and confirmed the snapshot graph.
    pub fn insert_snapshot(&self, id: &Hash, snap: &Snapshot) -> Result<()> {
        self.atomic_ref_change(|conn| insert_snapshot(conn, id, snap))
    }

    pub(crate) fn has_snapshot(&self, id: &Hash) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM snapshots WHERE id = ?1)",
            [id.to_hex()],
            |row| row.get(0),
        )?)
    }

    pub fn resolve_snapshot_prefix(&self, prefix: &str) -> Result<Vec<Hash>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM snapshots WHERE id LIKE ?1 ORDER BY timestamp DESC")?;
        let pattern = format!("{prefix}%");
        let rows = stmt
            .query_map(params![pattern], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter().map(|s| Hash::from_hex(&s)).collect()
    }

    pub fn delete_snapshot_row(&self, id: &Hash) -> Result<()> {
        let h = id.to_hex();
        self.conn.execute(
            "DELETE FROM snapshot_parents WHERE snapshot_id = ?1",
            params![h],
        )?;
        self.conn
            .execute("DELETE FROM snapshots WHERE id = ?1", params![h])?;
        Ok(())
    }

    pub fn list_snapshot_ids(&self) -> Result<Vec<Hash>> {
        let mut stmt = self.conn.prepare("SELECT id FROM snapshots")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter().map(|s| Hash::from_hex(&s)).collect()
    }
}

fn insert_snapshot(conn: &Connection, id: &Hash, snap: &Snapshot) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO snapshots (id, tree_id, author, actor_type, message, timestamp, gate_status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id.to_hex(),
            snap.tree_id.to_hex(),
            snap.author,
            snap.actor_type.as_str(),
            snap.message,
            snap.timestamp,
            snap.gate_summary.status_label(),
        ],
    )?;
    for (ord, parent) in snap.parents.iter().enumerate() {
        conn.execute(
            "INSERT OR IGNORE INTO snapshot_parents (snapshot_id, parent_id, ord)
             VALUES (?1, ?2, ?3)",
            params![id.to_hex(), parent.to_hex(), ord as i64],
        )?;
    }
    Ok(())
}
