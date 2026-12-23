use std::fs::{self, File};
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use rusqlite::{
    params, Connection, DatabaseName, OpenFlags, OptionalExtension, TransactionBehavior,
};

use crate::cas::Hash;
use crate::error::{Result, TalosError};

const LEGACY_SCHEMA: &str = include_str!("schema_v0.sql");
const RECOVERY_SCHEMA: &str = include_str!("schema_v1.sql");
const SCHEMA_VERSION: i64 = 4;

pub(super) fn open(path: &Path) -> Result<Connection> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let version = schema_version(&conn)?;
    check_version(version)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", true)?;

    if version < SCHEMA_VERSION {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = schema_version(&tx)?;
        check_version(version)?;
        if version == 0 {
            let empty = tx.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if empty {
                tx.execute_batch(LEGACY_SCHEMA)?;
            } else {
                validate_legacy(&tx)?;
                backup_legacy(path, parent)?;
            }
            tx.execute_batch(RECOVERY_SCHEMA)?;
            if !empty {
                seed_history(&tx, parent)?;
            }
        }
        if version < 2 {
            tx.execute_batch(include_str!("schema_v2.sql"))?;
        }
        if version < 3 {
            if version != 0 {
                backup_index(path, parent, ".pre-v3.bak")?;
            }
            tx.execute_batch(include_str!("schema_v3.sql"))?;
        }
        if version < 4 {
            if version != 0 {
                backup_index(path, parent, ".pre-v4.bak")?;
            }
            tx.execute_batch(include_str!("schema_v4.sql"))?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(conn)
}

fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

fn check_version(version: i64) -> Result<()> {
    if !(0..=SCHEMA_VERSION).contains(&version) {
        return Err(TalosError::InvalidOperation(format!(
            "unsupported index schema version {version}; upgrade Talos before opening this repository"
        )));
    }
    Ok(())
}

fn validate_legacy(conn: &Connection) -> Result<()> {
    let integrity: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(TalosError::InvalidOperation(format!(
            "invalid legacy index: {integrity}"
        )));
    }
    for table in [
        "working_stat",
        "staging",
        "refs",
        "snapshots",
        "snapshot_parents",
        "derivations",
        "derivation_edges",
        "locks",
        "layouts",
        "conflicts",
    ] {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(TalosError::InvalidOperation(format!(
                "legacy index is missing table {table}"
            )));
        }
    }
    Ok(())
}

fn backup_legacy(path: &Path, parent: &Path) -> Result<()> {
    backup_index(path, parent, ".pre-v1.bak")
}

fn backup_index(path: &Path, parent: &Path, suffix: &str) -> Result<()> {
    let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(Duration::from_secs(5))?;
    let temporary = tempfile::NamedTempFile::new_in(parent)?;
    source.backup(DatabaseName::Main, temporary.path(), None)?;
    temporary.as_file().sync_all()?;
    let mut backup_name = path.as_os_str().to_owned();
    backup_name.push(suffix);
    temporary
        .persist(Path::new(&backup_name))
        .map_err(|err| err.error)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

fn seed_history(conn: &Connection, parent: &Path) -> Result<()> {
    let now = Utc::now();
    let timestamp = now.to_rfc3339();
    conn.execute(
        "INSERT INTO reflog (reference, new_snapshot, actor, timestamp, operation, reason)
         SELECT name, target_snapshot_id, 'migration', ?1, 'initialize', 'existing reference'
         FROM refs ORDER BY name",
        [&timestamp],
    )?;
    let raw_head = match fs::read_to_string(parent.join("HEAD")) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.into()),
    };
    let trimmed = raw_head.trim();
    let head = if let Some(reference) = trimmed.strip_prefix("ref:") {
        conn.query_row(
            "SELECT target_snapshot_id FROM refs WHERE name = ?1",
            [reference.trim()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    } else if trimmed.is_empty() {
        None
    } else {
        Some(Hash::from_hex(trimmed)?.to_hex())
    };
    if let Some(head) = head {
        conn.execute(
            "INSERT INTO reflog (reference, new_snapshot, actor, timestamp, operation, reason)
             VALUES ('HEAD', ?1, 'migration', ?2, 'initialize', 'existing HEAD')",
            params![head, timestamp],
        )?;
    }
    conn.execute(
        "INSERT INTO gc_retention (snapshot_id, changed_at)
         SELECT snapshot, ?1 FROM (
            SELECT id AS snapshot FROM snapshots
            UNION SELECT new_snapshot FROM reflog
         )",
        [now.timestamp_millis()],
    )?;
    Ok(())
}
