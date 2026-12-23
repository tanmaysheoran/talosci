use super::SqliteIndex;
use crate::{cas::Hash, error::Result, objects::Derivation};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivationEdgeRow {
    pub derivation_id: Hash,
    /// `"in"` or `"out"`.
    pub direction: String,
    pub name: String,
    pub artifact_id: Hash,
}

impl SqliteIndex {
    /// Record a derivation, its receipt and its edges as one change.
    ///
    /// The caller must already have stored and confirmed the record and its artifacts.
    pub fn upsert_derivation(&self, id: &Hash, deriv: &Derivation) -> Result<()> {
        self.atomic_ref_change(|conn| upsert_derivation(conn, id, deriv))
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
        let mut stmt = self.conn.prepare(
            "SELECT id FROM derivations UNION SELECT derivation_id FROM derivation_receipts",
        )?;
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
        self.conn.execute(
            "DELETE FROM derivation_receipts WHERE derivation_id = ?1",
            params![h],
        )?;
        self.conn
            .execute("DELETE FROM derivations WHERE id = ?1", params![h])?;
        Ok(())
    }
}

fn upsert_derivation(conn: &Connection, id: &Hash, deriv: &Derivation) -> Result<()> {
    let metrics_json = serde_json::to_string(&deriv.metrics)?;
    let compute_json = serde_json::to_string(&deriv.compute)?;
    conn.execute(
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
    conn.execute(
        "INSERT OR IGNORE INTO derivation_receipts
             (derivation_id, derivation_key, stage, created_at)
             VALUES (?1, ?2, ?3, ?4)",
        params![
            id.to_hex(),
            deriv.derivation_key.to_hex(),
            deriv.stage,
            deriv.created_at,
        ],
    )?;
    conn.execute(
        "DELETE FROM derivation_edges WHERE derivation_id = ?1",
        params![id.to_hex()],
    )?;
    for (name, aid) in &deriv.inputs {
        conn.execute(
            "INSERT INTO derivation_edges (derivation_id, direction, name, artifact_id)
                 VALUES (?1, 'in', ?2, ?3)",
            params![id.to_hex(), name, aid.to_hex()],
        )?;
    }
    for (name, aid) in &deriv.outputs {
        conn.execute(
            "INSERT INTO derivation_edges (derivation_id, direction, name, artifact_id)
                 VALUES (?1, 'out', ?2, ?3)",
            params![id.to_hex(), name, aid.to_hex()],
        )?;
    }
    Ok(())
}
