use super::*;

pub(in crate::repo) type Entries = BTreeMap<String, TreeEntry>;

impl TalosRepo {
    pub(in crate::repo) fn entries(&self, revision: Option<Hash>) -> Result<Entries> {
        let Some(id) = revision else {
            return Ok(Entries::new());
        };
        let snapshot: Snapshot = self.objects.get(&id)?;
        let tree: Tree = self.objects.get(&snapshot.tree_id)?;
        let mut entries = Entries::new();
        for entry in tree.entries {
            if entries.insert(entry.path.clone(), entry).is_some() {
                return Err(TalosError::InvalidOperation("duplicate tree path".into()));
            }
        }
        Ok(entries)
    }

    pub(in crate::repo) fn staged_entries(&self) -> Result<Entries> {
        self.overlay(self.read_head()?.1, self.index.list_staging()?)
    }

    pub(in crate::repo) fn overlay(
        &self,
        head: Option<Hash>,
        staged: impl IntoIterator<Item = StagingRow>,
    ) -> Result<Entries> {
        let mut entries = self.entries(head)?;
        for row in staged {
            if let Some(artifact_id) = row.artifact_id.filter(|_| row.op != "delete") {
                entries.insert(
                    row.path.clone(),
                    TreeEntry {
                        path: row.path,
                        artifact_id,
                        mode: row.mode,
                        hydration: row.hydration,
                    },
                );
            } else {
                entries.remove(&row.path);
            }
        }
        Ok(entries)
    }

    pub(in crate::repo) fn refresh_stat(&self, entry: &TreeEntry, hydrated: bool) -> Result<()> {
        let art = self.get_artifact(&entry.artifact_id)?;
        self.index.upsert_working_stat(&WorkingStatRow {
            path: entry.path.clone(),
            artifact_id: entry.artifact_id,
            hydrated,
            content_hash: art.content_hash,
            size_bytes: art.size_bytes,
            mtime_ns: if hydrated {
                file_mtime_ns(&fs::symlink_metadata(self.checked_leaf(&entry.path)?)?)
            } else {
                0
            },
        })
    }

    pub(in crate::repo) fn stage_entry(&self, path: &str, entry: Option<&TreeEntry>) -> Result<()> {
        let in_head = self.entries(self.read_head()?.1)?.contains_key(path);
        self.stage_entry_op(path, entry, in_head)
    }

    pub(in crate::repo) fn stage_entry_op(
        &self,
        path: &str,
        entry: Option<&TreeEntry>,
        in_head: bool,
    ) -> Result<()> {
        if let Some(entry) = entry {
            let mut graph = Confirmation::new(self, Scope::Local)?;
            graph.artifact(&entry.artifact_id, entry.hydration)?;
            graph.finish()?;
        }
        self.index.upsert_staging(&StagingRow {
            path: path.into(),
            artifact_id: entry.map(|e| e.artifact_id),
            hydration: entry.map_or(Hydration::Eager, |e| e.hydration),
            mode: entry.map_or("0644", |e| e.mode.as_str()).into(),
            op: match entry {
                Some(_) if in_head => "modify",
                Some(_) => "add",
                None => "delete",
            }
            .into(),
        })
    }
}
