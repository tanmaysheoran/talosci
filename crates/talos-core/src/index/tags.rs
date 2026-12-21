use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::refs::{get_ref, update_ref};
use super::SqliteIndex;
use crate::{
    cas::Hash,
    error::{Result, TalosError},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagAnnotation {
    pub creator: String,
    pub created_at: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagInfo {
    pub name: String,
    pub target: Hash,
    pub annotation: Option<TagAnnotation>,
}

impl SqliteIndex {
    pub(crate) fn create_tag(
        &self,
        name: &str,
        target: &Hash,
        actor: &str,
        message: Option<&str>,
    ) -> Result<()> {
        let reference = format!("refs/tags/{name}");
        self.atomic_ref_change(|conn| {
            if get_ref(conn, &reference)?.is_some() {
                return Err(TalosError::RefAlreadyExists(name.to_string()));
            }
            update_ref(conn, &reference, None, *target, actor, "tag_create", "")?;
            if let Some(message) = message {
                conn.execute(
                    "INSERT INTO tag_metadata (ref_name, creator, created_at, message) VALUES (?1, ?2, ?3, ?4)",
                    params![reference, actor, Utc::now().to_rfc3339(), message],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn import_tag(&self, tag: &TagInfo, actor: &str) -> Result<()> {
        let reference = format!("refs/tags/{}", tag.name);
        self.atomic_ref_change(|conn| {
            if let Some(existing) = get_ref(conn, &reference)? {
                let annotation = conn.query_row(
                    "SELECT creator, created_at, message FROM tag_metadata WHERE ref_name = ?1",
                    [&reference],
                    |row| Ok(TagAnnotation { creator: row.get(0)?, created_at: row.get(1)?, message: row.get(2)? }),
                ).optional()?;
                if existing == tag.target && annotation == tag.annotation {
                    return Ok(());
                }
                return Err(TalosError::RefAlreadyExists(tag.name.clone()));
            }
            update_ref(conn, &reference, None, tag.target, actor, "tag_fetch", "")?;
            if let Some(annotation) = &tag.annotation {
                conn.execute(
                    "INSERT INTO tag_metadata (ref_name, creator, created_at, message) VALUES (?1, ?2, ?3, ?4)",
                    params![reference, annotation.creator, annotation.created_at, annotation.message],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn delete_tag(&self, name: &str, actor: &str) -> Result<bool> {
        self.delete_ref_logged(&format!("refs/tags/{name}"), None, actor, "tag_delete", "")
    }

    pub(crate) fn list_tags(&self) -> Result<Vec<TagInfo>> {
        let mut statement = self.conn.prepare(
            "SELECT substr(r.name, 11), r.target_snapshot_id, m.creator, m.created_at, m.message
             FROM refs r LEFT JOIN tag_metadata m ON m.ref_name = r.name
             WHERE substr(r.name, 1, 10) = 'refs/tags/' ORDER BY r.name",
        )?;
        let rows = statement.query_map([], |row| {
            let annotation = match row.get(2)? {
                Some(creator) => Some(TagAnnotation {
                    creator,
                    created_at: row.get(3)?,
                    message: row.get(4)?,
                }),
                None => None,
            };
            Ok((row.get(0)?, row.get::<_, String>(1)?, annotation))
        })?;
        rows.map(|row| {
            let (name, target, annotation) = row?;
            Ok(TagInfo {
                name,
                target: Hash::from_hex(&target)?,
                annotation,
            })
        })
        .collect()
    }
}
