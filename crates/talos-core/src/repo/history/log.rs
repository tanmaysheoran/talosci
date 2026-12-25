use std::cmp::Reverse;
use std::collections::BinaryHeap;

use chrono::DateTime;

use super::instants::{instant, parse_cutoff};
use super::*;

type Recency = (Option<DateTime<Utc>>, Reverse<usize>);

impl TalosRepo {
    pub fn log(&self, rev: Option<&str>, limit: usize) -> Result<Vec<LogEntry>> {
        self.log_since(rev, limit, None)
    }

    /// List history newest first by instant, optionally from a cutoff read by
    /// [`parse_cutoff`]. The walk starts at `rev`, so a parent never precedes the only child
    /// that leads to it, even when a clock was wrong.
    pub fn log_since(
        &self,
        rev: Option<&str>,
        limit: usize,
        since: Option<&str>,
    ) -> Result<Vec<LogEntry>> {
        let cutoff = since.map(parse_cutoff).transpose()?;
        let start = match rev {
            Some(r) => self.resolve_rev(r)?,
            None => match self.read_head()?.1 {
                Some(h) => h,
                None => return Ok(Vec::new()),
            },
        };

        let mut visited = HashSet::from([start]);
        let mut found: Vec<Option<(Hash, Snapshot)>> = Vec::new();
        let mut frontier: BinaryHeap<Recency> = BinaryHeap::new();
        let discover = |id: Hash, frontier: &mut BinaryHeap<Recency>, found: &mut Vec<_>| {
            let snap: Snapshot = self.objects.get(&id)?;
            frontier.push((instant(&snap.timestamp), Reverse(found.len())));
            found.push(Some((id, snap)));
            Ok::<_, TalosError>(())
        };
        discover(start, &mut frontier, &mut found)?;

        let mut tags = HashMap::<Hash, Vec<String>>::new();
        for tag in self.tag_list()? {
            tags.entry(tag.target).or_default().push(tag.name);
        }
        let mut entries = Vec::new();
        let promises = self.promises()?;
        while let Some((time, Reverse(position))) = frontier.pop() {
            let Some((id, snap)) = found[position].take() else {
                continue;
            };
            let parents = snap.parents.clone();
            if cutoff.is_none_or(|cutoff| time.is_some_and(|time| time >= cutoff)) {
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
            for parent in parents {
                if !self.is_deferred_parent(&promises, &id, &parent)? && visited.insert(parent) {
                    discover(parent, &mut frontier, &mut found)?;
                }
            }
        }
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
        for (child, parents) in &self.promises()?.parents {
            if (dists_a.contains_key(child) || dists_b.contains_key(child))
                && self.is_incomplete(parents)?
            {
                return Err(TalosError::InvalidOperation(
                    "merge ancestry crosses a shallow boundary; fetch --unshallow".into(),
                ));
            }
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
                if self.is_deferred_parent(&promises, &cur, &p)? {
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
