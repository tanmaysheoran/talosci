use super::SqliteIndex;
use crate::{cas::Hash, error::Result, objects::Hydration};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagingRow {
    pub path: String,
    pub artifact_id: Option<Hash>,
    pub hydration: Hydration,
    #[serde(default = "regular_mode")]
    pub mode: String,
    /// `"add"`, `"modify"`, or `"delete"`.
    pub op: String,
}

fn regular_mode() -> String {
    "0644".into()
}

impl SqliteIndex {
    pub fn upsert_staging(&self, row: &StagingRow) -> Result<()> {
        self.conn.execute(
            &self.local_sql(
                "INSERT INTO {staging} (path, artifact_id, hydration, op, mode)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET
               artifact_id = excluded.artifact_id,
               hydration = excluded.hydration,
               op = excluded.op,
               mode = excluded.mode",
            ),
            params![
                row.path,
                row.artifact_id.map(|h| h.to_hex()),
                row.hydration.as_str(),
                row.op,
                row.mode
            ],
        )?;
        Ok(())
    }

    pub fn list_staging(&self) -> Result<Vec<StagingRow>> {
        let mut stmt = self.conn.prepare(&self.local_sql(
            "SELECT path, artifact_id, hydration, op, mode FROM {staging} ORDER BY path",
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (path, aid, hyd, op, mode) = row?;
            let artifact_id = match aid {
                Some(h) => Some(Hash::from_hex(&h)?),
                None => None,
            };
            out.push(StagingRow {
                path,
                artifact_id,
                hydration: Hydration::from_str_lossy(&hyd),
                op,
                mode,
            });
        }
        Ok(out)
    }

    pub fn clear_staging(&self) -> Result<()> {
        self.conn
            .execute(&self.local_sql("DELETE FROM {staging}"), [])?;
        Ok(())
    }

    pub fn delete_staging(&self, path: &str) -> Result<()> {
        self.conn.execute(
            &self.local_sql("DELETE FROM {staging} WHERE path = ?1"),
            params![path],
        )?;
        Ok(())
    }
}
