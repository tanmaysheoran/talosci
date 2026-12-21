use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::reflog::insert_reflog;
use super::refs::get_ref;
use super::SqliteIndex;
use crate::{
    cas::Hash,
    error::{Result, TalosError},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchUpstream {
    pub remote: String,
    pub branch: String,
}

impl SqliteIndex {
    pub(crate) fn rename_branch(&self, old: &str, new: &str, actor: &str) -> Result<Hash> {
        self.atomic_ref_change(|conn| {
            let target =
                get_ref(conn, old)?.ok_or_else(|| TalosError::RefNotFound(old.to_string()))?;
            if get_ref(conn, new)?.is_some() {
                return Err(TalosError::RefAlreadyExists(new.to_string()));
            }
            conn.execute(
                "UPDATE refs SET name = ?1, updated_at = ?2 WHERE name = ?3",
                params![new, Utc::now().to_rfc3339(), old],
            )?;
            conn.execute(
                "UPDATE locks SET branch = ?1 WHERE branch = ?2",
                params![
                    new.trim_start_matches("refs/heads/"),
                    old.trim_start_matches("refs/heads/")
                ],
            )?;
            insert_reflog(conn, old, Some(target), None, actor, "branch_rename", new)?;
            insert_reflog(conn, new, None, Some(target), actor, "branch_rename", old)?;
            Ok(target)
        })
    }

    pub(crate) fn delete_branch(
        &self,
        name: &str,
        expected: Hash,
        actor: &str,
        force: bool,
    ) -> Result<bool> {
        self.delete_ref_logged(
            name,
            Some(expected),
            actor,
            "branch_delete",
            if force { "forced" } else { "merged" },
        )
    }

    pub(crate) fn set_branch_upstream(&self, name: &str, remote: &str, branch: &str) -> Result<()> {
        self.atomic_ref_change(|conn| {
            if get_ref(conn, name)?.is_none() {
                return Err(TalosError::RefNotFound(name.to_string()));
            }
            conn.execute(
                "INSERT INTO branch_upstreams (ref_name, remote, branch) VALUES (?1, ?2, ?3)
                 ON CONFLICT(ref_name) DO UPDATE SET remote = excluded.remote, branch = excluded.branch",
                params![name, remote, branch],
            )?;
            Ok(())
        })
    }

    pub(crate) fn unset_branch_upstream(&self, name: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM branch_upstreams WHERE ref_name = ?1", [name])?
            != 0)
    }

    pub(crate) fn get_branch_upstream(&self, name: &str) -> Result<Option<BranchUpstream>> {
        Ok(self
            .conn
            .query_row(
                "SELECT remote, branch FROM branch_upstreams WHERE ref_name = ?1",
                [name],
                |row| {
                    Ok(BranchUpstream {
                        remote: row.get(0)?,
                        branch: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }
}
