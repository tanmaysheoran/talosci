use super::*;

impl TalosRepo {
    /// Return `(optional_branch_name, optional_target_snapshot_id)`.
    pub fn read_head(&self) -> Result<(Option<String>, Option<Hash>)> {
        self.read_head_at(&self.talos_dir)
    }

    pub(in crate::repo) fn read_head_at(
        &self,
        control: &Path,
    ) -> Result<(Option<String>, Option<Hash>)> {
        let raw = fs::read_to_string(control.join(HEAD_FILE))?;
        let trimmed = raw.trim();
        if let Some(ref_name) = trimmed.strip_prefix("ref:") {
            let ref_name = ref_name.trim();
            let branch = ref_name.strip_prefix("refs/heads/").map(str::to_string);
            let target = self.index.get_ref(ref_name)?;
            Ok((branch, target))
        } else if trimmed.is_empty() {
            Ok((None, None))
        } else {
            Ok((None, Some(Hash::from_hex(trimmed)?)))
        }
    }

    pub(in crate::repo) fn current_head_ref_name(&self) -> Result<Option<String>> {
        let raw = fs::read_to_string(self.talos_dir.join(HEAD_FILE))?;
        let trimmed = raw.trim();
        Ok(trimmed.strip_prefix("ref:").map(|s| s.trim().to_string()))
    }

    pub fn resolve_rev(&self, rev: &str) -> Result<Hash> {
        let suffix_start = rev.find(['~', '^']).unwrap_or(rev.len());
        let (base, mut suffix) = rev.split_at(suffix_start);
        let mut target = self.resolve_base_revision(base)?;
        self.objects.get::<Snapshot>(&target)?;
        while !suffix.is_empty() {
            let operator = suffix.as_bytes()[0];
            let remainder = &suffix[1..];
            let split = remainder.find(['~', '^']).unwrap_or(remainder.len());
            let (digits, next) = remainder.split_at(split);
            let count = if digits.is_empty() {
                1
            } else {
                digits.parse::<usize>().map_err(|_| {
                    TalosError::InvalidOperation(format!(
                        "invalid ancestry selector in revision '{rev}'"
                    ))
                })?
            };
            if operator == b'^' && count != 0 {
                target = self.revision_parent(target, count - 1, rev)?;
            } else if operator == b'~' {
                for _ in 0..count {
                    target = self.revision_parent(target, 0, rev)?;
                }
            }
            suffix = next;
        }
        Ok(target)
    }

    fn revision_parent(&self, snapshot: Hash, index: usize, revision: &str) -> Result<Hash> {
        let snap: Snapshot = self.objects.get(&snapshot)?;
        let parent = snap
            .parents
            .get(index)
            .copied()
            .ok_or_else(|| TalosError::RefNotFound(revision.to_string()))?;
        if self.promises()?.parent(&snapshot, &parent) && !self.objects.exists(&parent) {
            return Err(TalosError::InvalidOperation(format!(
                "revision '{revision}' crosses a shallow boundary; fetch --deepen or --unshallow"
            )));
        }
        self.objects.get::<Snapshot>(&parent)?;
        Ok(parent)
    }

    fn resolve_base_revision(&self, rev: &str) -> Result<Hash> {
        if rev == "HEAD" {
            return self
                .read_head()?
                .1
                .ok_or_else(|| TalosError::RefNotFound("HEAD has no commits yet".into()));
        }
        if let Some((name, expression)) = rev.split_once("@{") {
            let ordinal = expression
                .strip_suffix('}')
                .filter(|value| {
                    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
                })
                .and_then(|index| index.parse::<i64>().ok())
                .ok_or_else(|| {
                    TalosError::InvalidOperation(format!("invalid reflog selector '{rev}'"))
                })?;
            let reference = self.reflog_reference(if name.is_empty() { "HEAD" } else { name })?;
            return self
                .index
                .reflog_entry(&reference, ordinal)?
                .and_then(|entry| entry.new_snapshot.or(entry.old_snapshot))
                .ok_or_else(|| TalosError::RefNotFound(rev.to_string()));
        }
        for category in ["heads", "tags", "remotes"] {
            if let Some(target) = self.index.get_ref(&format!("refs/{category}/{rev}"))? {
                return Ok(target);
            }
        }
        if let Some(target) = self.index.get_ref(rev)? {
            return Ok(target);
        }
        if rev.len() == 64 {
            if let Ok(target) = Hash::from_hex(rev) {
                if self.objects.exists(&target) {
                    return Ok(target);
                }
            }
        }
        if rev.len() >= 4 && rev.chars().all(|c| c.is_ascii_hexdigit()) {
            let matches = self
                .index
                .resolve_snapshot_prefix(&rev.to_ascii_lowercase())?;
            match matches.as_slice() {
                [target] => return Ok(*target),
                [] => (),
                _ => {
                    return Err(TalosError::InvalidOperation(format!(
                        "ambiguous snapshot prefix '{rev}' ({} matches)",
                        matches.len()
                    )))
                }
            }
        }
        Err(TalosError::RefNotFound(rev.to_string()))
    }

    pub(in crate::repo) fn head_tree(&self) -> Result<Option<Tree>> {
        match self.read_head()?.1 {
            Some(snap_id) => {
                let snap: Snapshot = self.objects.get(&snap_id)?;
                let tree: Tree = self.objects.get(&snap.tree_id)?;
                Ok(Some(tree))
            }
            None => Ok(None),
        }
    }
}
