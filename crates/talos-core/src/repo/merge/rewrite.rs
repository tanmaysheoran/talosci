use super::*;
use rusqlite::params;
use serde_json::{json, Value};

impl TalosRepo {
    pub fn amend(&self, message: Option<&str>) -> Result<Hash> {
        self.transition(|_| {
            if self.talos_dir.join("SEQUENCER").try_exists()? {
                if self.graph_pending()? {
                    return Err(TalosError::InvalidOperation(
                        "cannot amend during a merge-preserving rebase".into(),
                    ));
                }
                let mut state = self.read_sequence()?;
                if state.phase != "edit" {
                    return Err(TalosError::InvalidOperation(
                        "cannot amend this operation".into(),
                    ));
                }
                let id = self.amend_head(message)?;
                state.expected = id;
                self.save_sequence(&state)?;
                return Ok(id);
            }
            self.require_idle()?;
            self.amend_head(message)
        })
    }

    fn amend_head(&self, message: Option<&str>) -> Result<Hash> {
        let (old, mut snap) = self.get_snapshot("HEAD")?;
        if let Some(message) = message {
            snap.message = message.into();
        }
        self.rewrite(old, snap, "amend", &[])
    }

    pub(in crate::repo) fn record_rewrite(
        &self,
        original: Hash,
        replacement: Hash,
        actor: &str,
        operation: &str,
        validation_required: bool,
        created_at: &str,
    ) -> Result<()> {
        self.index.connection().execute(
            "INSERT INTO rewrite_map VALUES(?,?,?,?,?,?)",
            params![
                original.to_hex(),
                replacement.to_hex(),
                actor,
                operation,
                validation_required,
                created_at
            ],
        )?;
        Ok(())
    }

    pub(super) fn rewrite_originals(&self, snapshot: Hash) -> Result<Vec<Hash>> {
        let mut stmt = self
            .index
            .connection()
            .prepare_cached("SELECT original FROM rewrite_map WHERE replacement = ?1")?;
        let rows = stmt
            .query_map([snapshot.to_hex()], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(|h| Hash::from_hex(&h)).collect()
    }

    fn has_validation_required(&self, snapshot: Hash) -> Result<bool> {
        let flag: bool = self.index.connection().query_row(
            "SELECT EXISTS(SELECT 1 FROM rewrite_map WHERE replacement = ?1 AND validation_required = 1)",
            [snapshot.to_hex()],
            |row| row.get(0),
        )?;
        Ok(flag)
    }

    pub(super) fn rewrite(
        &self,
        old: Hash,
        mut snap: Snapshot,
        operation: &str,
        extra_originals: &[Hash],
    ) -> Result<Hash> {
        if !self.index.list_conflicts()?.is_empty() {
            return Err(TalosError::MergeConflict(
                "resolve outstanding conflicts first".into(),
            ));
        }
        let tree = Tree::new(self.staged_entries()?.into_values().collect());
        let id = self.objects.put(&tree)?;
        let changed = id != snap.tree_id;
        let invalidated = changed || !extra_originals.is_empty();
        if invalidated {
            snap.derivations.clear();
            snap.gate_summary = GateSummary::default();
        }
        let mut validation_required = invalidated || self.has_validation_required(old)?;
        if !validation_required {
            for orig in extra_originals {
                if self.has_validation_required(*orig)? {
                    validation_required = true;
                    break;
                }
            }
        }
        snap.tree_id = id;
        let rewritten_at = Utc::now().to_rfc3339();
        snap.timestamp = self.author_timestamp(&snap.author);
        snap.tags.clear();
        let new = self.write_snapshot(&snap, operation)?;
        let actor = self.effective_author();
        self.record_rewrite(
            old,
            new,
            &actor,
            operation,
            validation_required,
            &rewritten_at,
        )?;
        for orig in extra_originals {
            self.record_rewrite(
                *orig,
                new,
                &actor,
                operation,
                validation_required,
                &rewritten_at,
            )?;
        }
        Ok(new)
    }

    pub fn rewrite_info(&self, rev: &str) -> Result<Vec<Value>> {
        let target = self.resolve_rev(rev)?;
        let mut stmt = self.index.connection().prepare_cached(
            "SELECT original,actor,operation,validation_required,created_at
             FROM rewrite_map WHERE replacement=?",
        )?;
        let rows = stmt.query_map([target.to_hex()], |row| {
            Ok(json!({
                "original":row.get::<_,String>(0)?,"actor":row.get::<_,String>(1)?,
                "operation":row.get::<_,String>(2)?,"validation_required":row.get::<_,bool>(3)?,
                "created_at":row.get::<_,String>(4)?
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn linear_range(&self, base: &str, tip: &str) -> Result<Vec<Hash>> {
        let stop = self.resolve_rev(base)?;
        let mut id = self.resolve_rev(tip)?;
        let mut ids = vec![];
        while id != stop {
            let snap: Snapshot = self.objects.get(&id)?;
            ids.push(id);
            id = match snap.parents.as_slice() {
                [parent] => *parent,
                [] => {
                    return Err(TalosError::InvalidOperation(
                        "base is not an ancestor of tip".into(),
                    ))
                }
                _ => return Err(TalosError::InvalidOperation(
                    "linear replay cannot include merge commits; select a range after the merge"
                        .into(),
                )),
            };
        }
        ids.reverse();
        Ok(ids)
    }

    pub fn rebase_range(&self, upstream: &str, branch: &str) -> Result<Vec<Hash>> {
        let base = self
            .find_lca(self.resolve_rev(upstream)?, self.resolve_rev(branch)?)?
            .ok_or_else(|| TalosError::InvalidOperation("unrelated histories".into()))?;
        self.linear_range(&base.to_hex(), branch)
    }
}
