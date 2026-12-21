use chrono::DateTime;
use rusqlite::params;

use super::SqliteIndex;
use crate::{
    cas::Hash,
    error::{Result, TalosError},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GcPinKind {
    Snapshot,
    Artifact,
    Derivation,
    Chunk,
    Workspace,
}

impl GcPinKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Artifact => "artifact",
            Self::Derivation => "derivation",
            Self::Chunk => "chunk",
            Self::Workspace => "workspace",
        }
    }
}

impl SqliteIndex {
    pub fn pin_gc(&self, owner: &str, kind: GcPinKind, id: &Hash) -> Result<()> {
        self.conn.execute(
            "INSERT INTO gc_pins (owner, object_kind, object_id) VALUES (?1, ?2, ?3)
             ON CONFLICT DO NOTHING",
            params![owner, kind.as_str(), id.to_hex()],
        )?;
        Ok(())
    }

    pub fn unpin_gc(&self, owner: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM gc_pins WHERE owner = ?1", [owner])?;
        Ok(())
    }

    pub(crate) fn gc_pins(&self) -> Result<Vec<(GcPinKind, Hash)>> {
        let mut statement = self
            .conn
            .prepare("SELECT object_kind, object_id FROM gc_pins")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (kind, id) = row?;
            let kind = match kind.as_str() {
                "snapshot" => GcPinKind::Snapshot,
                "artifact" => GcPinKind::Artifact,
                "derivation" => GcPinKind::Derivation,
                "chunk" => GcPinKind::Chunk,
                "workspace" => GcPinKind::Workspace,
                _ => {
                    return Err(TalosError::InvalidOperation(format!(
                        "unknown GC pin kind '{kind}'"
                    )))
                }
            };
            Ok((kind, Hash::from_hex(&id)?))
        })
        .collect()
    }

    pub(crate) fn retained_snapshots(&self, cutoff: i64) -> Result<Vec<Hash>> {
        let mut statement = self
            .conn
            .prepare("SELECT snapshot_id FROM gc_retention WHERE changed_at >= ?1")?;
        let rows = statement.query_map([cutoff], |row| row.get::<_, String>(0))?;
        rows.map(|row| Hash::from_hex(&row?)).collect()
    }

    pub(crate) fn remove_snapshot_retention(&self, id: &Hash) -> Result<()> {
        self.conn.execute(
            "DELETE FROM gc_retention WHERE snapshot_id = ?1",
            [id.to_hex()],
        )?;
        Ok(())
    }

    pub(crate) fn stash_gc_roots(&self, cutoff: Option<i64>) -> Result<(Vec<Hash>, Vec<i64>)> {
        let mut statement = self
            .conn
            .prepare("SELECT id, base, staged, workspace, dropped_at FROM stashes")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                [row.get::<_, String>(1)?, row.get(2)?, row.get(3)?],
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut roots = Vec::new();
        let mut expired = Vec::new();
        for row in rows {
            let (id, snapshots, dropped) = row?;
            if let Some(dropped) = dropped {
                let dropped_at = DateTime::parse_from_rfc3339(&dropped).map_err(|_| {
                    TalosError::InvalidOperation(format!("invalid drop timestamp for stash {id}"))
                })?;
                if cutoff.is_none_or(|cutoff| dropped_at.timestamp_millis() < cutoff) {
                    expired.push(id);
                    continue;
                }
            }
            for snapshot in snapshots {
                roots.push(Hash::from_hex(&snapshot)?);
            }
        }
        Ok((roots, expired))
    }

    pub(crate) fn remove_expired_stash(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM stashes WHERE id = ?1 AND dropped_at IS NOT NULL",
            [id],
        )?;
        Ok(())
    }
}
