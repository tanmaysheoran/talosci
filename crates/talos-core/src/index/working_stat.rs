use super::SqliteIndex;
use crate::{cas::Hash, error::Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkingStatRow {
    pub path: String,
    pub mtime_ns: i64,
    pub size_bytes: u64,
    pub artifact_id: Hash,
    pub content_hash: Hash,
    pub hydrated: bool,
}

impl SqliteIndex {
    pub fn upsert_working_stat(&self, row: &WorkingStatRow) -> Result<()> {
        self.conn.execute(
            &self.local_sql("INSERT INTO {working_stat} (path, mtime_ns, size_bytes, artifact_id, content_hash, hydrated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(path) DO UPDATE SET
               mtime_ns = excluded.mtime_ns,
               size_bytes = excluded.size_bytes,
               artifact_id = excluded.artifact_id,
               content_hash = excluded.content_hash,
               hydrated = excluded.hydrated"),
            params![
                row.path,
                row.mtime_ns,
                row.size_bytes as i64,
                row.artifact_id.to_hex(),
                row.content_hash.to_hex(),
                if row.hydrated { 1 } else { 0 }
            ],
        )?;
        Ok(())
    }

    pub fn get_working_stat(&self, path: &str) -> Result<Option<WorkingStatRow>> {
        let row = self
            .conn
            .query_row(
                &self.local_sql(
                    "SELECT path, mtime_ns, size_bytes, artifact_id, content_hash, hydrated
                 FROM {working_stat} WHERE path = ?1",
                ),
                params![path],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((path, mtime_ns, size_bytes, aid, ch, hydrated)) => Ok(Some(WorkingStatRow {
                path,
                mtime_ns,
                size_bytes: size_bytes as u64,
                artifact_id: Hash::from_hex(&aid)?,
                content_hash: Hash::from_hex(&ch)?,
                hydrated: hydrated != 0,
            })),
            None => Ok(None),
        }
    }

    pub fn list_working_stats(&self) -> Result<Vec<WorkingStatRow>> {
        let mut stmt = self.conn.prepare(&self.local_sql(
            "SELECT path, mtime_ns, size_bytes, artifact_id, content_hash, hydrated
             FROM {working_stat} ORDER BY path",
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (path, mtime_ns, size_bytes, aid, ch, hydrated) = row?;
            out.push(WorkingStatRow {
                path,
                mtime_ns,
                size_bytes: size_bytes as u64,
                artifact_id: Hash::from_hex(&aid)?,
                content_hash: Hash::from_hex(&ch)?,
                hydrated: hydrated != 0,
            });
        }
        Ok(out)
    }

    pub fn clear_working_stat(&self) -> Result<()> {
        self.conn
            .execute(&self.local_sql("DELETE FROM {working_stat}"), [])?;
        Ok(())
    }

    pub fn delete_working_stat(&self, path: &str) -> Result<()> {
        self.conn.execute(
            &self.local_sql("DELETE FROM {working_stat} WHERE path = ?1"),
            params![path],
        )?;
        Ok(())
    }
}
