use super::*;

impl TalosRepo {
    pub fn log(&self, rev: Option<&str>, limit: usize) -> Result<Vec<LogEntry>> {
        let start = match rev {
            Some(r) => self.resolve_rev(r)?,
            None => match self.read_head()?.1 {
                Some(h) => h,
                None => return Ok(Vec::new()),
            },
        };

        let mut visited: HashSet<Hash> = HashSet::new();
        let mut queue: VecDeque<Hash> = VecDeque::new();
        queue.push_back(start);
        visited.insert(start);

        let mut tags = HashMap::<Hash, Vec<String>>::new();
        for tag in self.tag_list()? {
            tags.entry(tag.target).or_default().push(tag.name);
        }
        let mut entries = Vec::new();
        let promises = self.promises()?;
        while let Some(id) = queue.pop_front() {
            let snap: Snapshot = self.objects.get(&id)?;
            for &p in &snap.parents {
                if promises.parent(&id, &p) && !self.objects.exists(&p) {
                    continue;
                }
                if visited.insert(p) {
                    queue.push_back(p);
                }
            }
            entries.push(LogEntry {
                id,
                parents: snap.parents,
                tree_id: snap.tree_id,
                author: snap.author,
                actor_type: snap.actor_type,
                timestamp: snap.timestamp,
                message: snap.message,
                gate_summary: snap.gate_summary,
                derivation_count: snap.derivations.len(),
                tags: tags.remove(&id).unwrap_or_default(),
            });
            if limit > 0 && entries.len() >= limit {
                break;
            }
        }
        entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(entries)
    }

    pub(in crate::repo) fn find_lca(&self, a: Hash, b: Hash) -> Result<Option<Hash>> {
        let dists_a = self.ancestor_distances(a)?;
        let dists_b = self.ancestor_distances(b)?;
        if dists_a.contains_key(&b) {
            return Ok(Some(b));
        }
        if dists_b.contains_key(&a) {
            return Ok(Some(a));
        }
        if self.promises()?.parents.iter().any(|(child, parents)| {
            (dists_a.contains_key(child) || dists_b.contains_key(child))
                && parents.iter().any(|parent| !self.objects.exists(parent))
        }) {
            return Err(TalosError::InvalidOperation(
                "merge ancestry crosses a shallow boundary; fetch --unshallow".into(),
            ));
        }
        let mut best: Option<(Hash, usize)> = None;
        for (id, da) in dists_a {
            if let Some(&db) = dists_b.get(&id) {
                let score = da + db;
                if best.is_none_or(|(prior, s)| (score, id) < (s, prior)) {
                    best = Some((id, score));
                }
            }
        }
        Ok(best.map(|(h, _)| h))
    }

    pub(in crate::repo) fn ancestor_distances(&self, start: Hash) -> Result<HashMap<Hash, usize>> {
        let promises = self.promises()?;
        let mut dists = HashMap::new();
        let mut q = VecDeque::new();
        dists.insert(start, 0usize);
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            let d = dists[&cur];
            let snap: Snapshot = self.objects.get(&cur)?;
            for p in snap.parents {
                if promises.parent(&cur, &p) && !self.objects.exists(&p) {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(e) = dists.entry(p) {
                    e.insert(d + 1);
                    q.push_back(p);
                }
            }
        }
        Ok(dists)
    }
}
