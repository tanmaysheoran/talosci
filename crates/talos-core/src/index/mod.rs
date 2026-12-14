//! WAL-mode SQLite index (`.talos/index.sqlite`) per PLAN.md §1.4 & MESH_CODEC_PLAN.md §3.

use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Connection, DatabaseName, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::cas::Hash;
use crate::error::Result;
use crate::objects::{ConflictRecord, Derivation, Hydration, LockRecord, Snapshot};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkingStatRow {
    pub path: String,
    pub mtime_ns: i64,
    pub size_bytes: u64,
    pub artifact_id: Hash,
    pub content_hash: Hash,
    pub hydrated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagingRow {
    pub path: String,
    pub artifact_id: Option<Hash>,
    pub hydration: Hydration,
    /// `"add"`, `"modify"`, or `"delete"`.
    pub op: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefRow {
    pub name: String,
    pub target_snapshot_id: Hash,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutIndexRow {
    pub content_hash: Hash,
    pub encoding: String,
    pub layout_id: Hash,
    pub fallback_reason: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivationEdgeRow {
    pub derivation_id: Hash,
    /// `"in"` or `"out"`.
    pub direction: String,
    pub name: String,
    pub artifact_id: Hash,
}

pub struct SqliteIndex {
    conn: Connection,
}

impl SqliteIndex {
    pub fn backup_for_workspace(&self, path: &Path) -> Result<()> {
        self.conn.backup(DatabaseName::Main, path, None)?;
        let workspace = Self::open(path)?;
        workspace.conn.execute_batch(
            "BEGIN;
             DELETE FROM staging;
             DELETE FROM working_stat;
             DELETE FROM conflicts;
             DELETE FROM locks;
             COMMIT;",
        )?;
        Ok(())
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS working_stat (
                path TEXT PRIMARY KEY,
                mtime_ns INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL,
                artifact_id TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                hydrated INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS staging (
                path TEXT PRIMARY KEY,
                artifact_id TEXT,
                hydration TEXT NOT NULL,
                op TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS refs (
                name TEXT PRIMARY KEY,
                target_snapshot_id TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS snapshots (
                id TEXT PRIMARY KEY,
                tree_id TEXT NOT NULL,
                author TEXT NOT NULL,
                actor_type TEXT NOT NULL,
                message TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                gate_status TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS snapshot_parents (
                snapshot_id TEXT NOT NULL,
                parent_id TEXT NOT NULL,
                ord INTEGER NOT NULL,
                PRIMARY KEY (snapshot_id, ord)
            );

            CREATE TABLE IF NOT EXISTS derivations (
                id TEXT PRIMARY KEY,
                derivation_key TEXT UNIQUE NOT NULL,
                stage TEXT NOT NULL,
                profile TEXT NOT NULL,
                solver_digest TEXT NOT NULL,
                metrics_json TEXT NOT NULL,
                compute_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS derivation_edges (
                derivation_id TEXT NOT NULL,
                direction TEXT NOT NULL,
                name TEXT NOT NULL,
                artifact_id TEXT NOT NULL,
                PRIMARY KEY (derivation_id, direction, name)
            );
            CREATE INDEX IF NOT EXISTS idx_derivation_edges_artifact
                ON derivation_edges(artifact_id, direction);

            CREATE TABLE IF NOT EXISTS locks (
                path TEXT PRIMARY KEY,
                owner TEXT NOT NULL,
                branch TEXT NOT NULL,
                reason TEXT NOT NULL,
                acquired_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS layouts (
                content_hash TEXT PRIMARY KEY,
                encoding TEXT NOT NULL,
                layout_id TEXT NOT NULL,
                fallback_reason TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS conflicts (
                path TEXT PRIMARY KEY,
                base_artifact_id TEXT,
                ours_artifact_id TEXT,
                theirs_artifact_id TEXT,
                kind TEXT NOT NULL
            );
            ",
        )?;
        Ok(Self { conn })
    }

    // ---- Layouts ----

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

    // ---- Working Stat ----

    pub fn upsert_working_stat(&self, row: &WorkingStatRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO working_stat (path, mtime_ns, size_bytes, artifact_id, content_hash, hydrated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(path) DO UPDATE SET
               mtime_ns = excluded.mtime_ns,
               size_bytes = excluded.size_bytes,
               artifact_id = excluded.artifact_id,
               content_hash = excluded.content_hash,
               hydrated = excluded.hydrated",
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
                "SELECT path, mtime_ns, size_bytes, artifact_id, content_hash, hydrated
                 FROM working_stat WHERE path = ?1",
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
        let mut stmt = self.conn.prepare(
            "SELECT path, mtime_ns, size_bytes, artifact_id, content_hash, hydrated
             FROM working_stat ORDER BY path",
        )?;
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
        self.conn.execute("DELETE FROM working_stat", [])?;
        Ok(())
    }

    pub fn delete_working_stat(&self, path: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM working_stat WHERE path = ?1", params![path])?;
        Ok(())
    }

    // ---- Staging ----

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

    // ---- Refs ----

    pub fn set_ref(&self, name: &str, target: &Hash) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO refs (name, target_snapshot_id, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET
               target_snapshot_id = excluded.target_snapshot_id,
               updated_at = excluded.updated_at",
            params![name, target.to_hex(), now],
        )?;
        Ok(())
    }

    pub fn get_ref(&self, name: &str) -> Result<Option<Hash>> {
        let s: Option<String> = self
            .conn
            .query_row(
                "SELECT target_snapshot_id FROM refs WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        match s {
            Some(hex) => Ok(Some(Hash::from_hex(&hex)?)),
            None => Ok(None),
        }
    }

    pub fn compare_and_swap_ref(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
    ) -> Result<bool> {
        let now = Utc::now().to_rfc3339();
        let changed = match expected {
            Some(old) => self.conn.execute(
                "UPDATE refs SET target_snapshot_id = ?1, updated_at = ?2
                 WHERE name = ?3 AND target_snapshot_id = ?4",
                params![target.to_hex(), now, name, old.to_hex()],
            )?,
            None => self.conn.execute(
                "INSERT INTO refs (name, target_snapshot_id, updated_at)
                 VALUES (?1, ?2, ?3) ON CONFLICT(name) DO NOTHING",
                params![name, target.to_hex(), now],
            )?,
        };
        Ok(changed == 1)
    }

    pub fn delete_ref(&self, name: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM refs WHERE name = ?1", params![name])?;
        Ok(n > 0)
    }

    pub fn list_refs(&self, prefix: Option<&str>) -> Result<Vec<RefRow>> {
        let mut out = Vec::new();
        let query = if prefix.is_some() {
            "SELECT name, target_snapshot_id, updated_at FROM refs WHERE name LIKE ?1 ORDER BY name"
        } else {
            "SELECT name, target_snapshot_id, updated_at FROM refs ORDER BY name"
        };
        let mut stmt = self.conn.prepare(query)?;
        let rows = if let Some(p) = prefix {
            let pattern = format!("{p}%");
            stmt.query_map(params![pattern], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
        } else {
            stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
        };
        for (name, target, updated_at) in rows {
            out.push(RefRow {
                name,
                target_snapshot_id: Hash::from_hex(&target)?,
                updated_at,
            });
        }
        Ok(out)
    }

    // ---- Snapshots ----

    pub fn insert_snapshot(&self, id: &Hash, snap: &Snapshot) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO snapshots (id, tree_id, author, actor_type, message, timestamp, gate_status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id.to_hex(),
                snap.tree_id.to_hex(),
                snap.author,
                snap.actor_type.as_str(),
                snap.message,
                snap.timestamp,
                snap.gate_summary.status_label(),
            ],
        )?;
        for (ord, parent) in snap.parents.iter().enumerate() {
            self.conn.execute(
                "INSERT OR IGNORE INTO snapshot_parents (snapshot_id, parent_id, ord)
                 VALUES (?1, ?2, ?3)",
                params![id.to_hex(), parent.to_hex(), ord as i64],
            )?;
        }
        Ok(())
    }

    pub fn resolve_snapshot_prefix(&self, prefix: &str) -> Result<Vec<Hash>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM snapshots WHERE id LIKE ?1 ORDER BY timestamp DESC")?;
        let pattern = format!("{prefix}%");
        let rows = stmt
            .query_map(params![pattern], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter().map(|s| Hash::from_hex(&s)).collect()
    }

    pub fn delete_snapshot_row(&self, id: &Hash) -> Result<()> {
        let h = id.to_hex();
        self.conn.execute(
            "DELETE FROM snapshot_parents WHERE snapshot_id = ?1",
            params![h],
        )?;
        self.conn
            .execute("DELETE FROM snapshots WHERE id = ?1", params![h])?;
        Ok(())
    }

    pub fn list_snapshot_ids(&self) -> Result<Vec<Hash>> {
        let mut stmt = self.conn.prepare("SELECT id FROM snapshots")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter().map(|s| Hash::from_hex(&s)).collect()
    }

    // ---- Derivations & Lineage ----

    pub fn upsert_derivation(&self, id: &Hash, deriv: &Derivation) -> Result<()> {
        let metrics_json = serde_json::to_string(&deriv.metrics)?;
        let compute_json = serde_json::to_string(&deriv.compute)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO derivations
             (id, derivation_key, stage, profile, solver_digest, metrics_json, compute_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id.to_hex(),
                deriv.derivation_key.to_hex(),
                deriv.stage,
                deriv.profile,
                deriv.solver.digest,
                metrics_json,
                compute_json,
                deriv.created_at,
            ],
        )?;
        self.conn.execute(
            "DELETE FROM derivation_edges WHERE derivation_id = ?1",
            params![id.to_hex()],
        )?;
        for (name, aid) in &deriv.inputs {
            self.conn.execute(
                "INSERT INTO derivation_edges (derivation_id, direction, name, artifact_id)
                 VALUES (?1, 'in', ?2, ?3)",
                params![id.to_hex(), name, aid.to_hex()],
            )?;
        }
        for (name, aid) in &deriv.outputs {
            self.conn.execute(
                "INSERT INTO derivation_edges (derivation_id, direction, name, artifact_id)
                 VALUES (?1, 'out', ?2, ?3)",
                params![id.to_hex(), name, aid.to_hex()],
            )?;
        }
        Ok(())
    }

    pub fn lookup_derivation_by_key(&self, key: &Hash) -> Result<Option<Hash>> {
        let s: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM derivations WHERE derivation_key = ?1",
                params![key.to_hex()],
                |r| r.get(0),
            )
            .optional()?;
        match s {
            Some(hex) => Ok(Some(Hash::from_hex(&hex)?)),
            None => Ok(None),
        }
    }

    pub fn edges_for_artifact(
        &self,
        artifact_id: &Hash,
        direction: &str,
    ) -> Result<Vec<DerivationEdgeRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT derivation_id, direction, name, artifact_id
             FROM derivation_edges WHERE artifact_id = ?1 AND direction = ?2",
        )?;
        let rows = stmt
            .query_map(params![artifact_id.to_hex(), direction], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(did, dir, name, aid)| {
                Ok(DerivationEdgeRow {
                    derivation_id: Hash::from_hex(&did)?,
                    direction: dir,
                    name,
                    artifact_id: Hash::from_hex(&aid)?,
                })
            })
            .collect()
    }

    pub fn edges_for_derivation(&self, derivation_id: &Hash) -> Result<Vec<DerivationEdgeRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT derivation_id, direction, name, artifact_id
             FROM derivation_edges WHERE derivation_id = ?1",
        )?;
        let rows = stmt
            .query_map(params![derivation_id.to_hex()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(did, dir, name, aid)| {
                Ok(DerivationEdgeRow {
                    derivation_id: Hash::from_hex(&did)?,
                    direction: dir,
                    name,
                    artifact_id: Hash::from_hex(&aid)?,
                })
            })
            .collect()
    }

    pub fn list_derivation_ids(&self) -> Result<Vec<Hash>> {
        let mut stmt = self.conn.prepare("SELECT id FROM derivations")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter().map(|s| Hash::from_hex(&s)).collect()
    }

    pub fn delete_derivation_row(&self, id: &Hash) -> Result<()> {
        let h = id.to_hex();
        self.conn.execute(
            "DELETE FROM derivation_edges WHERE derivation_id = ?1",
            params![h],
        )?;
        self.conn
            .execute("DELETE FROM derivations WHERE id = ?1", params![h])?;
        Ok(())
    }

    // ---- Locks ----

    pub fn upsert_lock(&self, lock: &LockRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO locks (path, owner, branch, reason, acquired_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET
               owner = excluded.owner,
               branch = excluded.branch,
               reason = excluded.reason,
               acquired_at = excluded.acquired_at",
            params![
                lock.path,
                lock.owner,
                lock.branch,
                lock.reason,
                lock.acquired_at
            ],
        )?;
        Ok(())
    }

    pub fn get_lock(&self, path: &str) -> Result<Option<LockRecord>> {
        let row = self
            .conn
            .query_row(
                "SELECT path, owner, branch, reason, acquired_at FROM locks WHERE path = ?1",
                params![path],
                |r| {
                    Ok(LockRecord {
                        path: r.get(0)?,
                        owner: r.get(1)?,
                        branch: r.get(2)?,
                        reason: r.get(3)?,
                        acquired_at: r.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_locks(&self) -> Result<Vec<LockRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, owner, branch, reason, acquired_at FROM locks ORDER BY path")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LockRecord {
                    path: r.get(0)?,
                    owner: r.get(1)?,
                    branch: r.get(2)?,
                    reason: r.get(3)?,
                    acquired_at: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_lock(&self, path: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM locks WHERE path = ?1", params![path])?;
        Ok(n > 0)
    }

    // ---- Conflicts ----

    pub fn upsert_conflict(&self, c: &ConflictRecord) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO conflicts (path, base_artifact_id, ours_artifact_id, theirs_artifact_id, kind)
             VALUES (?1, ?2, ?3, ?4, ?5)",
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
        let row = self
            .conn
            .query_row(
                "SELECT path, base_artifact_id, ours_artifact_id, theirs_artifact_id, kind
                 FROM conflicts WHERE path = ?1",
                params![path],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((path, b, o, t, kind)) => Ok(Some(ConflictRecord {
                path,
                base_artifact_id: b.map(|s| Hash::from_hex(&s)).transpose()?,
                ours_artifact_id: o.map(|s| Hash::from_hex(&s)).transpose()?,
                theirs_artifact_id: t.map(|s| Hash::from_hex(&s)).transpose()?,
                kind,
            })),
            None => Ok(None),
        }
    }

    pub fn list_conflicts(&self) -> Result<Vec<ConflictRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, base_artifact_id, ours_artifact_id, theirs_artifact_id, kind
             FROM conflicts ORDER BY path",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(path, b, o, t, kind)| {
                Ok(ConflictRecord {
                    path,
                    base_artifact_id: b.map(|s| Hash::from_hex(&s)).transpose()?,
                    ours_artifact_id: o.map(|s| Hash::from_hex(&s)).transpose()?,
                    theirs_artifact_id: t.map(|s| Hash::from_hex(&s)).transpose()?,
                    kind,
                })
            })
            .collect()
    }

    pub fn delete_conflict(&self, path: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM conflicts WHERE path = ?1", params![path])?;
        Ok(n > 0)
    }

    pub fn clear_conflicts(&self) -> Result<()> {
        self.conn.execute("DELETE FROM conflicts", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_index_layouts_refs_locks_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let idx = SqliteIndex::open(&dir.path().join("index.sqlite")).unwrap();

        let ch = Hash::of_bytes(b"wing.stl");
        let lid = Hash::of_bytes(b"layout");
        idx.upsert_layout(&ch, "mesh-cells-v1", &lid, None).unwrap();
        let got = idx.get_layout(&ch).unwrap().unwrap();
        assert_eq!(got.encoding, "mesh-cells-v1");
        assert_eq!(got.layout_id, lid);

        let snap = Hash::of_bytes(b"snap1");
        idx.set_ref("refs/heads/main", &snap).unwrap();
        assert_eq!(idx.get_ref("refs/heads/main").unwrap(), Some(snap));

        idx.upsert_lock(&LockRecord {
            path: "cad/front_wing.step".to_string(),
            owner: "tanmay".to_string(),
            branch: "main".to_string(),
            reason: "adjust endplate".to_string(),
            acquired_at: "2026-12-14T00:00:00Z".to_string(),
        })
        .unwrap();
        assert_eq!(idx.list_locks().unwrap().len(), 1);
    }
}
