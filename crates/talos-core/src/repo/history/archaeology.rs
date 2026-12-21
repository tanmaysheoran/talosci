use super::*;
use serde_json::{json, Value};

impl TalosRepo {
    fn traced_parent_path(
        &self,
        path: &str,
        entry: &TreeEntry,
        before: &workspace::Entries,
        after: &workspace::Entries,
    ) -> Result<Option<String>> {
        if before.contains_key(path) {
            return Ok(Some(path.into()));
        }
        let hash = self.get_artifact(&entry.artifact_id)?.content_hash;
        let mut candidate = None;
        for (old_path, old) in before {
            if !after.contains_key(old_path)
                && old.mode == entry.mode
                && self.get_artifact(&old.artifact_id)?.content_hash == hash
            {
                if candidate.is_some() {
                    return Ok(None);
                }
                candidate = Some(old_path.clone());
            }
        }
        Ok(candidate)
    }

    /// Attribute an artifact revision to its introducing snapshot, tracing exact renames.
    pub fn artifact_blame(&self, raw: &str, revision: &str) -> Result<Value> {
        let mut path = self.normalize_rel_path(raw)?;
        let mut id = self.resolve_rev(revision)?;
        let mut tree = self.entries(Some(id))?;
        let observed = tree
            .get(&path)
            .cloned()
            .ok_or_else(|| TalosError::ObjectNotFound(format!("{revision}:{path}")))?;
        let hash = self.get_artifact(&observed.artifact_id)?.content_hash;
        loop {
            let snapshot: Snapshot = self.objects.get(&id)?;
            let current = &tree[&path];
            let mut source = None;
            for parent in &snapshot.parents {
                let before = self.entries(Some(*parent))?;
                if let Some(prior) = self.traced_parent_path(&path, current, &before, &tree)? {
                    if before[&prior].mode == current.mode
                        && self.get_artifact(&before[&prior].artifact_id)?.content_hash == hash
                    {
                        source = Some((*parent, prior, before));
                        break;
                    }
                }
            }
            if let Some((parent, prior, before)) = source {
                id = parent;
                path = prior;
                tree = before;
            } else {
                return Ok(json!({
                    "snapshot_id": id, "path": path, "artifact_id": observed.artifact_id,
                    "author": snapshot.author, "actor_type": snapshot.actor_type,
                    "timestamp": snapshot.timestamp,
                }));
            }
        }
    }

    /// Report selected JSON/YAML value changes along the first-parent history, newest first.
    pub fn parameter_history(&self, raw: &str, key: &str, revision: &str) -> Result<Vec<Value>> {
        let (mut id, stop) = self.history_range(revision)?;
        let mut path = self.normalize_rel_path(raw)?;
        let mut tree = self.entries(Some(id))?;
        let mut changes = Vec::new();
        loop {
            if Some(id) == stop {
                return Ok(changes);
            }
            let snapshot: Snapshot = self.objects.get(&id)?;
            let parent = snapshot.parents.first().copied();
            let before = self.entries(parent)?;
            let current = tree.get(&path);
            let prior_path = match current {
                Some(entry) => self.traced_parent_path(&path, entry, &before, &tree)?,
                None => before.contains_key(&path).then(|| path.clone()),
            };
            let prior = prior_path.as_deref().and_then(|p| before.get(p));
            if current.map(|e| e.artifact_id) != prior.map(|e| e.artifact_id) {
                let lookup = |entry: Option<&TreeEntry>| -> Result<Option<Value>> {
                    let Some(entry) = entry else { return Ok(None) };
                    let value =
                        parse_structured_bytes(&self.read_artifact_bytes(&entry.artifact_id)?)?;
                    Ok(if key.starts_with('/') || key.is_empty() {
                        value.pointer(key)
                    } else {
                        key.split('.')
                            .try_fold(&value, |value, segment| value.get(segment))
                    }
                    .cloned())
                };
                let old = lookup(prior)?;
                let new = lookup(current)?;
                if old != new {
                    changes.push(json!({
                        "snapshot_id": id, "path": path, "key": key,
                        "old_value": old, "new_value": new,
                        "old_present": old.is_some(), "new_present": new.is_some(),
                        "author": snapshot.author, "actor_type": snapshot.actor_type,
                        "timestamp": snapshot.timestamp,
                    }));
                }
            }
            match parent {
                Some(p) => id = p,
                None if stop.is_none() => return Ok(changes),
                None => {
                    return Err(TalosError::InvalidOperation(
                        "range start is not a first-parent ancestor".into(),
                    ))
                }
            }
            if let Some(prior_path) = prior_path {
                path = prior_path;
            }
            tree = before;
        }
    }

    /// Search immutable UTF-8 artifact lines at a revision or throughout a DAG range.
    pub fn historical_search(
        &self,
        needle: &str,
        revision: &str,
        raw_path: Option<&str>,
    ) -> Result<Vec<Value>> {
        if needle.is_empty() {
            return Err(TalosError::InvalidOperation("empty search pattern".into()));
        }
        let path = raw_path
            .map(|raw| self.normalize_rel_path(raw))
            .transpose()?;
        let (tip, base) = self.history_range(revision)?;
        let excluded = base
            .map(|id| self.ancestor_distances(id))
            .transpose()?
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let mut pending = VecDeque::from([tip]);
        let mut matches = Vec::new();
        let mut contents = HashMap::new();
        while let Some(id) = pending.pop_front() {
            if excluded.contains_key(&id) || !seen.insert(id) {
                continue;
            }
            let snapshot: Snapshot = self.objects.get(&id)?;
            let tree: Tree = self.objects.get(&snapshot.tree_id)?;
            if base.is_some() {
                pending.extend(snapshot.parents);
            }
            for entry in tree.entries {
                if path.as_ref().is_some_and(|p| {
                    p != &entry.path
                        && !entry
                            .path
                            .strip_prefix(p)
                            .is_some_and(|s| s.starts_with('/'))
                }) || entry.mode == "120000"
                {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    contents.entry(entry.artifact_id)
                {
                    let bytes = self.read_artifact_bytes(&entry.artifact_id)?;
                    let lines: Vec<_> = std::str::from_utf8(&bytes)
                        .ok()
                        .filter(|text| !text.contains('\0'))
                        .into_iter()
                        .flat_map(str::lines)
                        .enumerate()
                        .filter(|(_, line)| line.contains(needle))
                        .map(|(i, line)| (i + 1, line.to_owned()))
                        .collect();
                    slot.insert(lines);
                }
                for (line_number, line) in &contents[&entry.artifact_id] {
                    matches.push(json!({
                        "snapshot_id": id, "path": entry.path,
                        "line_number": line_number, "line": line,
                    }));
                }
            }
        }
        Ok(matches)
    }

    fn history_range(&self, revision: &str) -> Result<(Hash, Option<Hash>)> {
        match revision.split_once("..") {
            Some((base, tip)) => Ok((self.resolve_rev(tip)?, Some(self.resolve_rev(base)?))),
            None => Ok((self.resolve_rev(revision)?, None)),
        }
    }
}
