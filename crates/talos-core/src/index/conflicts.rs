use super::SqliteIndex;
use crate::{cas::Hash, error::Result, objects::ConflictRecord};
use rusqlite::params;

impl SqliteIndex {
    pub(crate) fn set_conflict_entries(
        &self,
        path: &str,
        ours: Option<&crate::objects::TreeEntry>,
        theirs: Option<&crate::objects::TreeEntry>,
    ) -> Result<()> {
        self.conn.execute(
            &self.local_sql("UPDATE {conflicts} SET entries=?2 WHERE path=?1"),
            params![path, serde_json::to_string(&(ours, theirs))?],
        )?;
        Ok(())
    }

    pub(crate) fn conflict_entries(
        &self,
        path: &str,
    ) -> Result<
        Option<(
            Option<crate::objects::TreeEntry>,
            Option<crate::objects::TreeEntry>,
        )>,
    > {
        let value: Option<String> = self.conn.query_row(
            &self.local_sql("SELECT entries FROM {conflicts} WHERE path=?1"),
            [path],
            |row| row.get(0),
        )?;
        Ok(value.map(|data| serde_json::from_str(&data)).transpose()?)
    }

    pub fn upsert_conflict(&self, c: &ConflictRecord) -> Result<()> {
        self.conn.execute(
            &self.local_sql("INSERT OR REPLACE INTO {conflicts} (path, base_artifact_id, ours_artifact_id, theirs_artifact_id, kind)
             VALUES (?1, ?2, ?3, ?4, ?5)"),
            params![
                c.path,
                c.base_artifact_id.map(|h| h.to_hex()),
                c.ours_artifact_id.map(|h| h.to_hex()),
                c.theirs_artifact_id.map(|h| h.to_hex()),
                c.kind,
            ],
        )?;
        Ok(())
    }

    pub fn get_conflict(&self, path: &str) -> Result<Option<ConflictRecord>> {
        Ok(self.conflicts(Some(path))?.pop())
    }

    pub fn list_conflicts(&self) -> Result<Vec<ConflictRecord>> {
        self.conflicts(None)
    }

    fn conflicts(&self, path: Option<&str>) -> Result<Vec<ConflictRecord>> {
        let mut stmt = self.conn.prepare(&self.local_sql(
            "SELECT path, base_artifact_id, ours_artifact_id, theirs_artifact_id, kind
             FROM {conflicts} WHERE ?1 IS NULL OR path = ?1 ORDER BY path",
        ))?;
        let mut rows = stmt.query([path])?;
        let mut conflicts = Vec::new();
        while let Some(row) = rows.next()? {
            let artifact = |column: usize| {
                row.get::<_, Option<String>>(column)?
                    .as_deref()
                    .map(Hash::from_hex)
                    .transpose()
            };
            conflicts.push(ConflictRecord {
                path: row.get(0)?,
                base_artifact_id: artifact(1)?,
                ours_artifact_id: artifact(2)?,
                theirs_artifact_id: artifact(3)?,
                kind: row.get(4)?,
            });
        }
        Ok(conflicts)
    }

    pub fn delete_conflict(&self, path: &str) -> Result<bool> {
        let n = self.conn.execute(
            &self.local_sql("DELETE FROM {conflicts} WHERE path = ?1"),
            params![path],
        )?;
        Ok(n > 0)
    }

    pub fn clear_conflicts(&self) -> Result<()> {
        self.conn
            .execute(&self.local_sql("DELETE FROM {conflicts}"), [])?;
        Ok(())
    }
}
