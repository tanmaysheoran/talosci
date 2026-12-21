use super::SqliteIndex;
use crate::{error::Result, objects::LockRecord};
use rusqlite::{params, OptionalExtension};

impl SqliteIndex {
    pub fn upsert_lock(&self, lock: &LockRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO locks (path, owner, branch, reason, acquired_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET
               owner = excluded.owner,
               branch = excluded.branch,
               reason = excluded.reason,
               acquired_at = excluded.acquired_at",
            params![
                lock.path,
                lock.owner,
                lock.branch,
                lock.reason,
                lock.acquired_at
            ],
        )?;
        Ok(())
    }

    pub fn get_lock(&self, path: &str) -> Result<Option<LockRecord>> {
        let row = self
            .conn
            .query_row(
                "SELECT path, owner, branch, reason, acquired_at FROM locks WHERE path = ?1",
                params![path],
                |r| {
                    Ok(LockRecord {
                        path: r.get(0)?,
                        owner: r.get(1)?,
                        branch: r.get(2)?,
                        reason: r.get(3)?,
                        acquired_at: r.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_locks(&self) -> Result<Vec<LockRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, owner, branch, reason, acquired_at FROM locks ORDER BY path")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LockRecord {
                    path: r.get(0)?,
                    owner: r.get(1)?,
                    branch: r.get(2)?,
                    reason: r.get(3)?,
                    acquired_at: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_lock(&self, path: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM locks WHERE path = ?1", params![path])?;
        Ok(n > 0)
    }
}
