use super::*;

impl TalosRepo {
    pub fn lock(&self, raw_path: &str, owner: Option<&str>, reason: &str) -> Result<LockRecord> {
        let _guard = self.write_lock()?;
        let rel = self.normalize_rel_path(raw_path)?;
        let (branch_opt, _) = self.read_head()?;
        let branch = branch_opt.unwrap_or_else(|| "detached".to_string());
        let explicit_owner = owner.map(str::to_string);
        let owner = explicit_owner
            .clone()
            .unwrap_or_else(|| self.effective_lock_owner());

        if let Some(existing) = self.index.get_lock(&rel)? {
            let owned = match explicit_owner.as_deref() {
                Some(o) => existing.owner == o,
                None => self.owns_lock(&existing.owner),
            };
            if !owned || existing.branch != branch {
                return Err(TalosError::PathLocked {
                    path: rel,
                    owner: existing.owner,
                    branch: existing.branch,
                });
            }
        }
        let rec = LockRecord {
            path: rel,
            owner,
            branch,
            reason: reason.to_string(),
            acquired_at: Utc::now().to_rfc3339(),
        };
        self.index.upsert_lock(&rec)?;
        Ok(rec)
    }

    pub fn unlock(&self, raw_path: &str, force: bool) -> Result<()> {
        let _guard = self.write_lock()?;
        let rel = self.normalize_rel_path(raw_path)?;
        if let Some(existing) = self.index.get_lock(&rel)? {
            if !force && !self.owns_lock(&existing.owner) {
                return Err(TalosError::PathLocked {
                    path: rel,
                    owner: existing.owner,
                    branch: existing.branch,
                });
            }
            self.index.delete_lock(&rel)?;
            Ok(())
        } else {
            Err(TalosError::InvalidOperation(format!(
                "path '{rel}' is not locked"
            )))
        }
    }
}

impl TalosRepo {
    pub fn pin_gc(&self, owner: &str, kind: crate::index::GcPinKind, id: &Hash) -> Result<()> {
        let _lock = self.write_lock()?;
        self.index.pin_gc(owner, kind, id)
    }
    pub fn unpin_gc(&self, owner: &str) -> Result<()> {
        let _lock = self.write_lock()?;
        self.index.unpin_gc(owner)
    }
}
