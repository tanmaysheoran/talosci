use super::SqliteIndex;
use crate::{cas::Hash, error::Result};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutIndexRow {
    pub content_hash: Hash,
    pub encoding: String,
    pub layout_id: Hash,
    pub fallback_reason: Option<String>,
    pub created_at: String,
}

impl SqliteIndex {
    pub fn upsert_layout(
        &self,
        content_hash: &Hash,
        encoding: &str,
        layout_id: &Hash,
        fallback_reason: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO layouts (content_hash, encoding, layout_id, fallback_reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(content_hash) DO UPDATE SET
               encoding = excluded.encoding,
               layout_id = excluded.layout_id,
               fallback_reason = excluded.fallback_reason,
               created_at = excluded.created_at",
            params![
                content_hash.to_hex(),
                encoding,
                layout_id.to_hex(),
                fallback_reason,
                now
            ],
        )?;
        Ok(())
    }

    pub fn get_layout(&self, content_hash: &Hash) -> Result<Option<LayoutIndexRow>> {
        let row = self
            .conn
            .query_row(
                "SELECT content_hash, encoding, layout_id, fallback_reason, created_at
                 FROM layouts WHERE content_hash = ?1",
                params![content_hash.to_hex()],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((ch, encoding, lid, fallback_reason, created_at)) => Ok(Some(LayoutIndexRow {
                content_hash: Hash::from_hex(&ch)?,
                encoding,
                layout_id: Hash::from_hex(&lid)?,
                fallback_reason,
                created_at,
            })),
            None => Ok(None),
        }
    }

    pub fn list_layouts(&self) -> Result<Vec<LayoutIndexRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT content_hash, encoding, layout_id, fallback_reason, created_at FROM layouts",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (ch, encoding, lid, fallback_reason, created_at) = row?;
            out.push(LayoutIndexRow {
                content_hash: Hash::from_hex(&ch)?,
                encoding,
                layout_id: Hash::from_hex(&lid)?,
                fallback_reason,
                created_at,
            });
        }
        Ok(out)
    }

    pub fn delete_layout(&self, content_hash: &Hash) -> Result<()> {
        self.conn.execute(
            "DELETE FROM layouts WHERE content_hash = ?1",
            params![content_hash.to_hex()],
        )?;
        Ok(())
    }
}
