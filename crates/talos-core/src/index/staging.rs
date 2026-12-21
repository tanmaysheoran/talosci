use super::SqliteIndex;
use crate::{cas::Hash, error::Result, objects::Hydration};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagingRow {
    pub path: String,
    pub artifact_id: Option<Hash>,
    pub hydration: Hydration,
    /// `"add"`, `"modify"`, or `"delete"`.
    pub op: String,
}

impl SqliteIndex {
    pub fn upsert_staging(&self, row: &StagingRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO staging (path, artifact_id, hydration, op)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(path) DO UPDATE SET
               artifact_id = excluded.artifact_id,
               hydration = excluded.hydration,
               op = excluded.op",
            params![
                row.path,
                row.artifact_id.map(|h| h.to_hex()),
                row.hydration.as_str(),
                row.op
            ],
        )?;
        Ok(())
    }

    pub fn list_staging(&self) -> Result<Vec<StagingRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, artifact_id, hydration, op FROM staging ORDER BY path")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (path, aid, hyd, op) = row?;
            let artifact_id = match aid {
                Some(h) => Some(Hash::from_hex(&h)?),
                None => None,
            };
            out.push(StagingRow {
                path,
                artifact_id,
                hydration: Hydration::from_str_lossy(&hyd),
                op,
            });
        }
        Ok(out)
    }

    pub fn clear_staging(&self) -> Result<()> {
        self.conn.execute("DELETE FROM staging", [])?;
        Ok(())
    }

    pub fn delete_staging(&self, path: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM staging WHERE path = ?1", params![path])?;
        Ok(())
    }
}
