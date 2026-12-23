//! Durable per-workspace mesh merge operation, group, candidate, decision, and GC root persistence.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::SqliteIndex;
use crate::cas::Hash;
use crate::error::{Result, TalosError};

/// Durable state row for one mesh merge or replay operation scoped to a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshOperationRow {
    pub workspace_id: i64,
    pub operation_id: String,
    pub active: bool,
    pub kind: String,
    pub phase: String,
    pub operation_generation: i64,
    pub actor: String,
    pub target_ref: Option<String>,
    pub expected_target: Option<Hash>,
    pub source_ref: Option<String>,
    pub expected_source: Option<Hash>,
    pub base_snapshot: Option<Hash>,
    pub ours_snapshot: Option<Hash>,
    pub theirs_snapshot: Option<Hash>,
    pub base_evidence_json: String,
    pub pre_state_digest: Hash,
    pub enclosing_cursor: Option<String>,
    pub policy_digest: Hash,
    pub metadata_json: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Durable group comparison and outcome row belonging to a `mesh_operations` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshGroupRow {
    pub workspace_id: i64,
    pub operation_id: String,
    pub group_key: String,
    pub comparison_generation: i64,
    pub base_digest: Option<Hash>,
    pub ours_digest: Option<Hash>,
    pub theirs_digest: Option<Hash>,
    pub origin: String,
    pub ours_change: String,
    pub theirs_change: String,
    pub identity_kind: String,
    pub outcome: String,
    pub reason_codes_json: String,
    pub active_draft_id: Option<Hash>,
    pub active_candidate_id: Option<Hash>,
    pub counts_json: String,
    pub region_count: i64,
    pub dependencies_json: String,
    pub group_json: String,
}

/// Immutable draft or validated candidate descriptor bound to its canonical digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshCandidateRow {
    pub workspace_id: i64,
    pub operation_id: String,
    pub candidate_id: Hash,
    pub group_key: String,
    pub comparison_generation: i64,
    pub is_draft: bool,
    pub format_version: i64,
    pub descriptor_json: String,
    pub validation_digest: Option<Hash>,
    pub parent_draft_id: Option<Hash>,
    pub creation_generation: i64,
    pub created_at: String,
}

/// Append-only operator resolution or candidate approval record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshDecisionRow {
    pub id: i64,
    pub workspace_id: i64,
    pub operation_id: String,
    pub group_key: String,
    pub operation_generation: i64,
    pub comparison_generation: i64,
    pub region_id: Option<String>,
    pub action: String,
    pub candidate_or_draft_id: Option<Hash>,
    pub request_id: Option<String>,
    pub actor: String,
    pub payload_json: String,
    pub created_at: String,
}

fn opt_hex(h: Option<Hash>) -> Option<String> {
    h.map(|v| v.to_hex())
}

fn parse_opt_hex(s: Option<String>) -> Result<Option<Hash>> {
    s.map(|v| Hash::from_hex(&v)).transpose()
}

impl SqliteIndex {
    pub fn active_mesh_operation(&self) -> Result<Option<MeshOperationRow>> {
        self.conn
            .query_row(
                "SELECT workspace_id, operation_id, active, kind, phase, operation_generation,
                        actor, target_ref, expected_target, source_ref, expected_source,
                        base_snapshot, ours_snapshot, theirs_snapshot, base_evidence_json,
                        pre_state_digest, enclosing_cursor, policy_digest, metadata_json,
                        created_at, updated_at
                 FROM mesh_operations WHERE workspace_id = ?1 AND active = 1",
                [self.worktree_id],
                row_to_operation,
            )
            .optional()?
            .transpose()
    }

    pub fn upsert_mesh_operation(&self, op: &MeshOperationRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO mesh_operations (
                workspace_id, operation_id, active, kind, phase, operation_generation,
                actor, target_ref, expected_target, source_ref, expected_source,
                base_snapshot, ours_snapshot, theirs_snapshot, base_evidence_json,
                pre_state_digest, enclosing_cursor, policy_digest, metadata_json,
                created_at, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)
            ON CONFLICT(workspace_id, operation_id) DO UPDATE SET
                active = excluded.active,
                phase = excluded.phase,
                operation_generation = excluded.operation_generation,
                target_ref = excluded.target_ref,
                expected_target = excluded.expected_target,
                source_ref = excluded.source_ref,
                expected_source = excluded.expected_source,
                enclosing_cursor = excluded.enclosing_cursor,
                policy_digest = excluded.policy_digest,
                metadata_json = excluded.metadata_json,
                updated_at = excluded.updated_at",
            params![
                op.workspace_id,
                op.operation_id,
                i64::from(op.active),
                op.kind,
                op.phase,
                op.operation_generation,
                op.actor,
                op.target_ref,
                opt_hex(op.expected_target),
                op.source_ref,
                opt_hex(op.expected_source),
                opt_hex(op.base_snapshot),
                opt_hex(op.ours_snapshot),
                opt_hex(op.theirs_snapshot),
                op.base_evidence_json,
                op.pre_state_digest.to_hex(),
                op.enclosing_cursor,
                op.policy_digest.to_hex(),
                op.metadata_json,
                op.created_at,
                op.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_mesh_operation(&self, operation_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM mesh_operations WHERE workspace_id = ?1 AND operation_id = ?2",
            params![self.worktree_id, operation_id],
        )?;
        Ok(())
    }

    pub fn upsert_mesh_group(&self, g: &MeshGroupRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO mesh_groups (
                workspace_id, operation_id, group_key, comparison_generation,
                base_digest, ours_digest, theirs_digest, origin, ours_change, theirs_change,
                identity_kind, outcome, reason_codes_json, active_draft_id, active_candidate_id,
                counts_json, region_count, dependencies_json, group_json
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
            ON CONFLICT(workspace_id, operation_id, group_key) DO UPDATE SET
                comparison_generation = excluded.comparison_generation,
                base_digest = excluded.base_digest,
                ours_digest = excluded.ours_digest,
                theirs_digest = excluded.theirs_digest,
                origin = excluded.origin,
                ours_change = excluded.ours_change,
                theirs_change = excluded.theirs_change,
                identity_kind = excluded.identity_kind,
                outcome = excluded.outcome,
                reason_codes_json = excluded.reason_codes_json,
                active_draft_id = excluded.active_draft_id,
                active_candidate_id = excluded.active_candidate_id,
                counts_json = excluded.counts_json,
                region_count = excluded.region_count,
                dependencies_json = excluded.dependencies_json,
                group_json = excluded.group_json",
            params![
                g.workspace_id,
                g.operation_id,
                g.group_key,
                g.comparison_generation,
                opt_hex(g.base_digest),
                opt_hex(g.ours_digest),
                opt_hex(g.theirs_digest),
                g.origin,
                g.ours_change,
                g.theirs_change,
                g.identity_kind,
                g.outcome,
                g.reason_codes_json,
                opt_hex(g.active_draft_id),
                opt_hex(g.active_candidate_id),
                g.counts_json,
                g.region_count,
                g.dependencies_json,
                g.group_json,
            ],
        )?;
        Ok(())
    }

    pub fn list_mesh_groups(&self, operation_id: &str) -> Result<Vec<MeshGroupRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT workspace_id, operation_id, group_key, comparison_generation,
                    base_digest, ours_digest, theirs_digest, origin, ours_change, theirs_change,
                    identity_kind, outcome, reason_codes_json, active_draft_id, active_candidate_id,
                    counts_json, region_count, dependencies_json, group_json
             FROM mesh_groups WHERE workspace_id = ?1 AND operation_id = ?2
             ORDER BY group_key",
        )?;
        let rows = stmt.query_map(params![self.worktree_id, operation_id], row_to_group)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row??);
        }
        Ok(out)
    }

    pub fn insert_mesh_candidate(&self, c: &MeshCandidateRow) -> Result<()> {
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT descriptor_json FROM mesh_candidates
                 WHERE workspace_id = ?1 AND operation_id = ?2 AND candidate_id = ?3",
                params![c.workspace_id, c.operation_id, c.candidate_id.to_hex()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(prior) = existing {
            if prior != c.descriptor_json {
                return Err(TalosError::InvalidOperation(format!(
                    "immutable candidate {} descriptor mismatch",
                    c.candidate_id
                )));
            }
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO mesh_candidates (
                workspace_id, operation_id, candidate_id, group_key, comparison_generation,
                is_draft, format_version, descriptor_json, validation_digest, parent_draft_id,
                creation_generation, created_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                c.workspace_id,
                c.operation_id,
                c.candidate_id.to_hex(),
                c.group_key,
                c.comparison_generation,
                i64::from(c.is_draft),
                c.format_version,
                c.descriptor_json,
                opt_hex(c.validation_digest),
                opt_hex(c.parent_draft_id),
                c.creation_generation,
                c.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_mesh_candidate(
        &self,
        operation_id: &str,
        candidate_id: &Hash,
    ) -> Result<Option<MeshCandidateRow>> {
        self.conn
            .query_row(
                "SELECT workspace_id, operation_id, candidate_id, group_key, comparison_generation,
                        is_draft, format_version, descriptor_json, validation_digest,
                        parent_draft_id, creation_generation, created_at
                 FROM mesh_candidates
                 WHERE workspace_id = ?1 AND operation_id = ?2 AND candidate_id = ?3",
                params![self.worktree_id, operation_id, candidate_id.to_hex()],
                row_to_candidate,
            )
            .optional()?
            .transpose()
    }

    pub fn append_mesh_decision(&self, d: &MeshDecisionRow) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO mesh_decisions (
                workspace_id, operation_id, group_key, operation_generation,
                comparison_generation, region_id, action, candidate_or_draft_id,
                request_id, actor, payload_json, created_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                d.workspace_id,
                d.operation_id,
                d.group_key,
                d.operation_generation,
                d.comparison_generation,
                d.region_id,
                d.action,
                opt_hex(d.candidate_or_draft_id),
                d.request_id,
                d.actor,
                d.payload_json,
                d.created_at,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_mesh_decisions(&self, operation_id: &str) -> Result<Vec<MeshDecisionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, workspace_id, operation_id, group_key, operation_generation,
                    comparison_generation, region_id, action, candidate_or_draft_id,
                    request_id, actor, payload_json, created_at
             FROM mesh_decisions WHERE workspace_id = ?1 AND operation_id = ?2 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![self.worktree_id, operation_id], row_to_decision)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row??);
        }
        Ok(out)
    }

    pub fn add_mesh_root(&self, operation_id: &str, kind: &str, id: &Hash) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO mesh_roots (workspace_id, operation_id, root_kind, object_id)
             VALUES (?1, ?2, ?3, ?4)",
            params![self.worktree_id, operation_id, kind, id.to_hex()],
        )?;
        Ok(())
    }

    pub fn all_mesh_roots(&self) -> Result<Vec<(String, Hash)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT root_kind, object_id FROM mesh_roots")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (kind, hex) = row?;
            out.push((kind, Hash::from_hex(&hex)?));
        }
        Ok(out)
    }

    pub fn list_derivation_receipts_by_key(&self, key: &Hash) -> Result<Vec<Hash>> {
        let mut stmt = self.conn.prepare(
            "SELECT derivation_id FROM derivation_receipts WHERE derivation_key = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([key.to_hex()], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(Hash::from_hex(&row?)?);
        }
        Ok(out)
    }
}

fn row_to_operation(r: &rusqlite::Row<'_>) -> rusqlite::Result<Result<MeshOperationRow>> {
    let expected_target: Option<String> = r.get(8)?;
    let expected_source: Option<String> = r.get(10)?;
    let base: Option<String> = r.get(11)?;
    let ours: Option<String> = r.get(12)?;
    let theirs: Option<String> = r.get(13)?;
    let pre: String = r.get(15)?;
    let policy: String = r.get(17)?;
    Ok((|| {
        Ok(MeshOperationRow {
            workspace_id: r.get(0)?,
            operation_id: r.get(1)?,
            active: r.get::<_, i64>(2)? != 0,
            kind: r.get(3)?,
            phase: r.get(4)?,
            operation_generation: r.get(5)?,
            actor: r.get(6)?,
            target_ref: r.get(7)?,
            expected_target: parse_opt_hex(expected_target)?,
            source_ref: r.get(9)?,
            expected_source: parse_opt_hex(expected_source)?,
            base_snapshot: parse_opt_hex(base)?,
            ours_snapshot: parse_opt_hex(ours)?,
            theirs_snapshot: parse_opt_hex(theirs)?,
            base_evidence_json: r.get(14)?,
            pre_state_digest: Hash::from_hex(&pre)?,
            enclosing_cursor: r.get(16)?,
            policy_digest: Hash::from_hex(&policy)?,
            metadata_json: r.get(18)?,
            created_at: r.get(19)?,
            updated_at: r.get(20)?,
        })
    })())
}

fn row_to_group(r: &rusqlite::Row<'_>) -> rusqlite::Result<Result<MeshGroupRow>> {
    let base: Option<String> = r.get(4)?;
    let ours: Option<String> = r.get(5)?;
    let theirs: Option<String> = r.get(6)?;
    let draft: Option<String> = r.get(13)?;
    let cand: Option<String> = r.get(14)?;
    Ok((|| {
        Ok(MeshGroupRow {
            workspace_id: r.get(0)?,
            operation_id: r.get(1)?,
            group_key: r.get(2)?,
            comparison_generation: r.get(3)?,
            base_digest: parse_opt_hex(base)?,
            ours_digest: parse_opt_hex(ours)?,
            theirs_digest: parse_opt_hex(theirs)?,
            origin: r.get(7)?,
            ours_change: r.get(8)?,
            theirs_change: r.get(9)?,
            identity_kind: r.get(10)?,
            outcome: r.get(11)?,
            reason_codes_json: r.get(12)?,
            active_draft_id: parse_opt_hex(draft)?,
            active_candidate_id: parse_opt_hex(cand)?,
            counts_json: r.get(15)?,
            region_count: r.get(16)?,
            dependencies_json: r.get(17)?,
            group_json: r.get(18)?,
        })
    })())
}

fn row_to_candidate(r: &rusqlite::Row<'_>) -> rusqlite::Result<Result<MeshCandidateRow>> {
    let cid: String = r.get(2)?;
    let vdig: Option<String> = r.get(8)?;
    let pdraft: Option<String> = r.get(9)?;
    Ok((|| {
        Ok(MeshCandidateRow {
            workspace_id: r.get(0)?,
            operation_id: r.get(1)?,
            candidate_id: Hash::from_hex(&cid)?,
            group_key: r.get(3)?,
            comparison_generation: r.get(4)?,
            is_draft: r.get::<_, i64>(5)? != 0,
            format_version: r.get(6)?,
            descriptor_json: r.get(7)?,
            validation_digest: parse_opt_hex(vdig)?,
            parent_draft_id: parse_opt_hex(pdraft)?,
            creation_generation: r.get(10)?,
            created_at: r.get(11)?,
        })
    })())
}

fn row_to_decision(r: &rusqlite::Row<'_>) -> rusqlite::Result<Result<MeshDecisionRow>> {
    let cand: Option<String> = r.get(8)?;
    Ok((|| {
        Ok(MeshDecisionRow {
            id: r.get(0)?,
            workspace_id: r.get(1)?,
            operation_id: r.get(2)?,
            group_key: r.get(3)?,
            operation_generation: r.get(4)?,
            comparison_generation: r.get(5)?,
            region_id: r.get(6)?,
            action: r.get(7)?,
            candidate_or_draft_id: parse_opt_hex(cand)?,
            request_id: r.get(9)?,
            actor: r.get(10)?,
            payload_json: r.get(11)?,
            created_at: r.get(12)?,
        })
    })())
}
