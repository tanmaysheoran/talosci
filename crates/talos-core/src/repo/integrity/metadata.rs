use super::*;
use crate::index::GcPinKind;
use crate::repo::history::validate_ref_name;

impl Check {
    pub(super) fn roots(&mut self, index: &SqliteIndex, config: &RepoConfig) -> Result<()> {
        self.indexed_snapshots(index)?;
        self.reference_roots(index, config)?;
        if table_exists(index, "reflog")? {
            let mut statement = index.connection().prepare(
                "SELECT DISTINCT new_snapshot FROM reflog
                 WHERE new_snapshot IS NOT NULL
                   AND operation IN ('commit', 'amend', 'revert', 'cherry-pick', 'rebase')",
            )?;
            for row in statement.query_map([], |row| row.get::<_, String>(0))? {
                if let Some(id) = self.note("snapshot publication reflog", Hash::from_hex(&row?)) {
                    self.local_snapshots.insert(id);
                }
            }
        }
        if table_exists(index, "gc_retention")? {
            self.add("snapshot", index.retained_snapshots(i64::MIN)?);
        }
        if table_exists(index, "stashes")? {
            self.add("snapshot", index.stash_gc_roots(Some(i64::MIN))?.0);
        }
        self.add("derivation", index.list_derivation_ids()?);
        if table_exists(index, "mesh_roots")? {
            for (kind, id) in index.all_mesh_roots()? {
                match kind.as_str() {
                    "snapshot" => self.add("snapshot", [id]),
                    "artifact" => self.add("artifact:required", [id]),
                    "derivation" => self.add("derivation", [id]),
                    "chunk" => {
                        self.required.insert(id);
                    }
                    other => {
                        self.report
                            .errors
                            .insert(format!("unknown mesh root kind '{other}'"));
                    }
                }
            }
        }
        if table_exists(index, "gc_pins")? {
            for (kind, id) in index.gc_pins()? {
                match kind {
                    GcPinKind::Snapshot => self.add("snapshot", [id]),
                    GcPinKind::Artifact => self.add("artifact", [id]),
                    GcPinKind::Derivation => self.add("derivation", [id]),
                    GcPinKind::Chunk => {
                        self.required.insert(id);
                    }
                    GcPinKind::Workspace => (),
                }
            }
        }
        Ok(())
    }

    fn reference_roots(&mut self, index: &SqliteIndex, config: &RepoConfig) -> Result<()> {
        let mut stmt = index
            .connection()
            .prepare("SELECT name, target_snapshot_id FROM refs")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (name, raw) = row?;
            self.has_local_branches |= name.starts_with("refs/heads/");
            if let Some(id) = self.note(format_args!("ref '{name}'"), Hash::from_hex(&raw)) {
                let legacy_remote = name
                    .strip_prefix("refs/remotes/")
                    .and_then(|tail| tail.split_once('/'))
                    .and_then(|(remote, _)| config.remotes.get(remote))
                    .is_some_and(|spec| !config.repo.offline || !is_network_url(&spec.url));
                if !self.objects.exists(&id) {
                    self.report
                        .errors
                        .insert(format!("ref '{name}' points to missing snapshot {id}"));
                }
                self.add(
                    if legacy_remote {
                        "snapshot:remote"
                    } else {
                        "snapshot"
                    },
                    [id],
                );
                self.refs.insert(name, id);
            }
        }
        Ok(())
    }

    pub(super) fn workspace_roots(&mut self, index: &SqliteIndex, dir: &Path) -> Result<()> {
        let mut staging = index.connection().prepare(
            &index.local_sql("SELECT artifact_id FROM {staging} WHERE artifact_id IS NOT NULL"),
        )?;
        let rows = staging.query_map([], |row| row.get::<_, String>(0))?;
        for id in rows {
            if let Some(id) = self.note("staging", Hash::from_hex(&id?)) {
                self.add("artifact:required", [id]);
            }
        }
        self.add(
            "artifact:required",
            index
                .list_working_stats()?
                .into_iter()
                .filter(|row| row.hydrated)
                .map(|row| row.artifact_id),
        );
        for row in index.list_conflicts()? {
            self.add(
                "artifact",
                [
                    row.base_artifact_id,
                    row.ours_artifact_id,
                    row.theirs_artifact_id,
                ]
                .into_iter()
                .flatten(),
            );
        }
        for name in [HEAD_FILE, MERGE_HEAD_FILE] {
            let file = dir.join(name);
            match fs::read_to_string(&file) {
                Ok(text) => {
                    let target = if name == HEAD_FILE {
                        self.head_target(index, text.trim())
                    } else {
                        Hash::from_hex(text.trim()).map(Some)
                    };
                    if let Some(Some(id)) = self.note(file.display(), target) {
                        self.add("snapshot", [id]);
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound && name != HEAD_FILE => {
                }
                Err(error) => {
                    self.note(file.display(), Err::<(), _>(error.into()));
                }
            }
        }
        Ok(())
    }

    fn head_target(&self, index: &SqliteIndex, value: &str) -> Result<Option<Hash>> {
        let reference = value.strip_prefix("ref:").map(str::trim);
        if !value.is_empty() && reference.is_none() {
            return Hash::from_hex(value).map(Some);
        }
        let has_history = if table_exists(index, "reflog")? {
            index.connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM reflog WHERE reference=?1)",
                [index.head_reflog_reference()],
                |row| row.get::<_, bool>(0),
            )?
        } else {
            !self.snapshots.is_empty()
        };
        let Some(reference) = reference else {
            return if index.workspace_id() != 0 && !has_history {
                Ok(None)
            } else {
                Err(TalosError::InvalidOperation("empty HEAD".into()))
            };
        };
        let valid = reference
            .strip_prefix("refs/heads/")
            .is_some_and(|branch| validate_ref_name(branch).is_ok());
        if !valid {
            return Err(TalosError::InvalidOperation(format!(
                "invalid symbolic HEAD target '{reference}'"
            )));
        }
        if let Some(id) = self.refs.get(reference) {
            return Ok(Some(*id));
        }
        if index.workspace_id() == 0 && !has_history && !self.has_local_branches {
            return Ok(None);
        }
        Err(TalosError::InvalidOperation(format!(
            "dangling symbolic ref '{reference}'"
        )))
    }

    fn indexed_snapshots(&mut self, index: &SqliteIndex) -> Result<()> {
        let mut stmt = index
            .connection()
            .prepare("SELECT id, tree_id FROM snapshots")?;
        for row in stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (id, tree) = row?;
            if let Some(id) = self.note("snapshot index", Hash::from_hex(&id)) {
                self.add("snapshot", [id]);
                if let Some(tree) = self.note(
                    format_args!("snapshot {id} tree index"),
                    Hash::from_hex(&tree),
                ) {
                    self.snapshots.insert(id, (tree, Vec::new()));
                }
            }
        }
        let mut stmt = index.connection().prepare(
            "SELECT snapshot_id, parent_id, ord FROM snapshot_parents ORDER BY snapshot_id, ord",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (id, parent, ordinal) = row?;
            let parsed = Hash::from_hex(&id).and_then(|id| Ok((id, Hash::from_hex(&parent)?)));
            if let Some((id, parent)) =
                self.note(format_args!("snapshot {id} parent index"), parsed)
            {
                if let Some(record) = self.snapshots.get_mut(&id) {
                    if ordinal != record.1.len() as i64 {
                        self.report.errors.insert(format!(
                            "snapshot {id}: invalid parent index position {ordinal}"
                        ));
                    }
                    record.1.push(parent);
                } else {
                    self.report.errors.insert(format!(
                        "snapshot {id}: parent index refers to an absent snapshot row"
                    ));
                    self.add("snapshot", [id]);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn table_exists(index: &SqliteIndex, table: &str) -> Result<bool> {
    Ok(index.connection().query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )?)
}
