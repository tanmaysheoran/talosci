use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::reflog::insert_reflog;
use super::SqliteIndex;
use crate::{cas::Hash, error::Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefRow {
    pub name: String,
    pub target_snapshot_id: Hash,
    pub updated_at: String,
}

impl SqliteIndex {
    pub fn set_ref(&self, name: &str, target: &Hash) -> Result<()> {
        self.set_ref_logged(name, target, &default_actor(), ref_operation(name), "")
    }

    pub fn set_ref_logged(
        &self,
        name: &str,
        target: &Hash,
        actor: &str,
        operation: &str,
        reason: &str,
    ) -> Result<()> {
        self.atomic_ref_change(|conn| {
            let old = get_ref(conn, name)?;
            update_ref(conn, name, old, *target, actor, operation, reason)
        })
    }

    pub fn get_ref(&self, name: &str) -> Result<Option<Hash>> {
        get_ref(&self.conn, name)
    }

    pub fn compare_and_swap_ref(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
    ) -> Result<bool> {
        self.compare_and_swap_ref_logged(
            name,
            expected,
            target,
            &default_actor(),
            ref_operation(name),
            "",
        )
    }

    pub fn compare_and_swap_ref_logged(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
        actor: &str,
        operation: &str,
        reason: &str,
    ) -> Result<bool> {
        self.atomic_ref_change(|conn| {
            let old = get_ref(conn, name)?;
            if old.as_ref() != expected {
                return Ok(false);
            }
            update_ref(conn, name, old, *target, actor, operation, reason)?;
            Ok(true)
        })
    }

    pub fn delete_ref(&self, name: &str) -> Result<bool> {
        self.delete_ref_logged(name, None, &default_actor(), "ref_delete", "")
    }

    pub(crate) fn delete_ref_logged(
        &self,
        name: &str,
        expected: Option<Hash>,
        actor: &str,
        operation: &str,
        reason: &str,
    ) -> Result<bool> {
        self.atomic_ref_change(|conn| {
            let Some(old) = get_ref(conn, name)? else {
                return Ok(false);
            };
            if expected.is_some_and(|expected| expected != old) {
                return Ok(false);
            }
            conn.execute("DELETE FROM refs WHERE name = ?1", [name])?;
            insert_reflog(conn, name, Some(old), None, actor, operation, reason)?;
            Ok(true)
        })
    }

    pub fn list_refs(&self, prefix: Option<&str>) -> Result<Vec<RefRow>> {
        let mut statement = self.conn.prepare(
            "SELECT name, target_snapshot_id, updated_at FROM refs
             WHERE ?1 IS NULL OR substr(name, 1, length(?1)) = ?1 ORDER BY name",
        )?;
        let rows = statement.query_map([prefix], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (name, target, updated_at) = row?;
            Ok(RefRow {
                name,
                target_snapshot_id: Hash::from_hex(&target)?,
                updated_at,
            })
        })
        .collect()
    }

    pub(super) fn atomic_ref_change<T>(
        &self,
        change: impl FnOnce(&Connection) -> Result<T>,
    ) -> Result<T> {
        if self.conn.is_autocommit() {
            let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
            let result = change(&tx)?;
            tx.commit()?;
            return Ok(result);
        }
        self.conn.execute_batch("SAVEPOINT talos_ref_change")?;
        match change(&self.conn) {
            Ok(result) => {
                self.conn
                    .execute_batch("RELEASE SAVEPOINT talos_ref_change")?;
                Ok(result)
            }
            Err(error) => {
                self.conn.execute_batch(
                    "ROLLBACK TO SAVEPOINT talos_ref_change; RELEASE SAVEPOINT talos_ref_change;",
                )?;
                Err(error)
            }
        }
    }
}

pub(super) fn get_ref(conn: &Connection, name: &str) -> Result<Option<Hash>> {
    let value: Option<String> = conn
        .query_row(
            "SELECT target_snapshot_id FROM refs WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?;
    value.map(|target| Hash::from_hex(&target)).transpose()
}

pub(super) fn update_ref(
    conn: &Connection,
    name: &str,
    old: Option<Hash>,
    target: Hash,
    actor: &str,
    operation: &str,
    reason: &str,
) -> Result<()> {
    if old == Some(target) {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO refs (name, target_snapshot_id, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(name) DO UPDATE SET
             target_snapshot_id = excluded.target_snapshot_id, updated_at = excluded.updated_at",
        params![name, target.to_hex(), Utc::now().to_rfc3339()],
    )?;
    insert_reflog(conn, name, old, Some(target), actor, operation, reason)
}

fn default_actor() -> String {
    std::env::var("TALOS_AUTHOR")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "engineer".to_string())
}

fn ref_operation(name: &str) -> &'static str {
    if name.starts_with("refs/remotes/") {
        "remote_tracking_update"
    } else {
        "ref_update"
    }
}
