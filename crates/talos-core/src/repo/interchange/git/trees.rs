use super::*;
use crate::repo::workspace::file_mode::{EXECUTABLE, LINK, REGULAR};

impl TalosRepo {
    pub(super) fn import_git_tree(
        &self,
        root: &Path,
        oid: &str,
        losses: &mut BTreeSet<String>,
    ) -> Result<Hash> {
        let mut entries = Vec::new();
        let mut links = BTreeMap::new();
        let listing = git(root, &["ls-tree", "-rz", "--full-tree", oid], &[])?;
        for row in listing
            .split(|byte| *byte == 0)
            .filter(|row| !row.is_empty())
        {
            let (fields, path) = text(row)?
                .split_once('\t')
                .ok_or_else(|| invalid("malformed Git tree row"))?;
            let fields: Vec<_> = fields.split_whitespace().collect();
            let [mode, kind, id] = fields.as_slice() else {
                return Err(invalid("malformed Git tree metadata"));
            };
            let mode = match (*mode, *kind) {
                ("100644", "blob") => REGULAR,
                ("100755", "blob") => EXECUTABLE,
                ("120000", "blob") => LINK,
                (mode, _) => {
                    losses.insert(format!("omitted '{path}' with Git mode {mode}"));
                    continue;
                }
            };
            portable_path(path)?;
            let blob = git(root, &["cat-file", "blob", id], &[])?;
            let (artifact_id, content_hash) = if mode == LINK {
                let (id, artifact, _, _) = self.ingest_link(path, &blob)?;
                (id, artifact.content_hash)
            } else {
                let report = self.ingest_bytes(path, &blob)?;
                (report.artifact_id, report.content_hash)
            };
            if content_hash != Hash::of_bytes(&blob) {
                return Err(invalid(format!("codec changed Git payload '{path}'")));
            }
            if mode == LINK {
                links.insert(path, blob);
            }
            entries.push(TreeEntry {
                path: path.into(),
                artifact_id,
                mode: mode.into(),
                hydration: Hydration::Eager,
            });
        }
        let link_paths = links.keys().copied().collect();
        for (path, bytes) in &links {
            safe_tree_link(path, bytes, &link_paths)?;
        }
        self.objects.put(&Tree::new(entries))
    }

    pub(super) fn export_git_tree(
        &self,
        root: &Path,
        tree_id: &Hash,
        losses: &mut BTreeSet<String>,
    ) -> Result<String> {
        git(root, &["read-tree", "--empty"], &[])?;
        let tree: Tree = self.objects.get(tree_id)?;
        let link_paths = tree
            .entries
            .iter()
            .filter(|entry| entry.mode == LINK)
            .map(|entry| entry.path.as_str())
            .collect();
        let mut index = Vec::new();
        for entry in &tree.entries {
            portable_path(&entry.path)?;
            let bytes = self.read_artifact_bytes(&entry.artifact_id)?;
            let mode = match entry.mode.as_str() {
                EXECUTABLE => "100755",
                REGULAR => "100644",
                LINK => {
                    safe_tree_link(&entry.path, &bytes, &link_paths)?;
                    LINK
                }
                other => {
                    losses.insert(format!(
                        "normalized Talos mode {other} to 0644 at '{}'",
                        entry.path
                    ));
                    "100644"
                }
            };
            let oid = export_raw(root, "blob", &bytes)?;
            write!(index, "{mode} {oid}\t{}\0", entry.path)?;
        }
        git(root, &["update-index", "-z", "--index-info"], &index)?;
        let tree = git(root, &["write-tree"], &[])?;
        Ok(text(&tree)?.trim().to_owned())
    }
}
