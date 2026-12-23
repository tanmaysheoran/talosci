use super::*;
use crate::polymesh::revision::{
    discover_group_dir, GenerationEvidence, MeshGroupKey, MeshMember, MeshMemberRole, MeshRevision,
};

impl TalosRepo {
    /// Collect a representation-independent `MeshRevision` from a pinned tree map without writing to the repo.
    pub fn read_mesh_revision(
        &self,
        entries: &BTreeMap<String, TreeEntry>,
        dir_path: &str,
        evidence: GenerationEvidence,
    ) -> Result<Option<MeshRevision>> {
        let Some(group_key) = MeshGroupKey::from_dir(dir_path) else {
            return Ok(None);
        };
        let mut members = Vec::new();
        for (path, entry) in entries {
            let Some((found_dir, member_rel)) = discover_group_dir(path) else {
                continue;
            };
            if found_dir != group_key.dir_path {
                continue;
            }
            let art = self.get_artifact(&entry.artifact_id)?;
            members.push(MeshMember {
                relative_path: path.clone(),
                member_path: member_rel.clone(),
                artifact_id: entry.artifact_id,
                content_hash: art.content_hash,
                size: art.size_bytes,
                mode: entry.mode.clone(),
                role: MeshMemberRole::classify(&member_rel),
            });
        }
        if members.is_empty() {
            return Ok(None);
        }
        Ok(Some(MeshRevision::from_members(
            group_key, members, evidence,
        )?))
    }

    /// Materialize all members of a `MeshRevision` into a private directory with full verification and zero repo writes.
    pub fn materialize_mesh_revision_readonly(
        &self,
        revision: &MeshRevision,
        dest_dir: &Path,
    ) -> Result<()> {
        fs::create_dir_all(dest_dir)?;
        let mut decoder = PolyMeshDecoder::default();
        for member in &revision.inventory {
            if member.mode == workspace::file_mode::LINK {
                return Err(TalosError::InvalidOperation(format!(
                    "refusing to materialize symbolic link inside polyMesh at '{}'",
                    member.relative_path
                )));
            }
            let layout = self.load_layout(&member.content_hash)?;
            if layout.size_bytes != member.size {
                return Err(TalosError::InvalidOperation(format!(
                    "layout size mismatch for '{}'",
                    member.relative_path
                )));
            }
            let dest = dest_dir.join(&member.member_path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            decode_layout_to_file_with_cache(&layout, &self.chunks, &dest, &mut decoder)?;
        }
        Ok(())
    }

    /// Read an `Artifact` metadata object by ID.
    pub fn get_artifact(&self, artifact_id: &Hash) -> Result<Artifact> {
        self.objects.get(artifact_id)
    }

    /// Return all `TreeEntry` items for the snapshot resolved by `rev`.
    pub fn snapshot_tree(&self, rev: &str) -> Result<Tree> {
        let snap_id = self.resolve_rev(rev)?;
        let snap: Snapshot = self.objects.get(&snap_id)?;
        self.objects.get(&snap.tree_id)
    }

    /// Return the full `Snapshot` object + hash resolved by `rev`.
    pub fn get_snapshot(&self, rev: &str) -> Result<(Hash, Snapshot)> {
        let snap_id = self.resolve_rev(rev)?;
        let snap: Snapshot = self.objects.get(&snap_id)?;
        Ok((snap_id, snap))
    }

    /// Decode and return raw bytes of `rel_path` directly from historical snapshot `rev` (read-only).
    pub fn read_snapshot_file(&self, rev: &str, raw_path: &str) -> Result<Vec<u8>> {
        let rel = self.normalize_rel_path(raw_path)?;
        let tree = self.snapshot_tree(rev)?;
        let entry = tree
            .entries
            .iter()
            .find(|e| e.path == rel)
            .ok_or_else(|| TalosError::ObjectNotFound(format!("{rev}:{rel}")))?;
        self.read_artifact_bytes(&entry.artifact_id)
    }

    /// Decode a reduced-resolution UI `PreviewMesh` for `rel_path` in historical snapshot `rev`.
    pub fn mesh_preview_at_rev(
        &self,
        rev: &str,
        raw_path: &str,
        max_triangles: u32,
    ) -> Result<PreviewMesh> {
        let rel = self.normalize_rel_path(raw_path)?;
        let tree = self.snapshot_tree(rev)?;
        let entry = tree
            .entries
            .iter()
            .find(|e| e.path == rel)
            .ok_or_else(|| TalosError::ObjectNotFound(format!("{rev}:{rel}")))?;
        let art: Artifact = self.objects.get(&entry.artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        self.preview_layout(&rel, &layout, max_triangles)
    }

    pub fn load_layout(&self, content_hash: &Hash) -> Result<Layout> {
        let row = self
            .index
            .get_layout(content_hash)?
            .ok_or_else(|| TalosError::LayoutNotFound(content_hash.to_hex()))?;
        let layout: Layout = self.objects.get(&row.layout_id)?;
        if layout.content_hash != *content_hash {
            return Err(TalosError::ContentHashMismatch {
                expected: content_hash.to_hex(),
                actual: layout.content_hash.to_hex(),
            });
        }
        layout.validate()?;
        Ok(layout)
    }

    pub fn read_artifact_bytes(&self, artifact_id: &Hash) -> Result<Vec<u8>> {
        let art: Artifact = self.objects.get(artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        decode_layout(&layout, &self.chunks)
    }

    pub(in crate::repo) fn resolve_content_hash(&self, path_or_hash: &str) -> Result<Hash> {
        if path_or_hash.len() == 64 {
            if let Ok(h) = Hash::from_hex(path_or_hash) {
                if self.index.get_layout(&h)?.is_some() {
                    return Ok(h);
                }
                if let Ok(art) = self.objects.get::<Artifact>(&h) {
                    return Ok(art.content_hash);
                }
            }
        }
        let rel = self.normalize_rel_path(path_or_hash)?;
        if let Some(ws) = self.index.get_working_stat(&rel)? {
            return Ok(ws.content_hash);
        }
        if let Some(tree) = self.head_tree()? {
            if let Some(e) = tree.entry_map().get(rel.as_str()) {
                let art: Artifact = self.objects.get(&e.artifact_id)?;
                return Ok(art.content_hash);
            }
        }
        Err(TalosError::LayoutNotFound(path_or_hash.to_string()))
    }

    pub(in crate::repo) fn resolve_artifact_or_hash(&self, target: &str) -> Result<Hash> {
        if target.len() == 64 {
            if let Ok(h) = Hash::from_hex(target) {
                return Ok(h);
            }
        }
        let rel = self.normalize_rel_path(target)?;
        if let Some(tree) = self.head_tree()? {
            if let Some(e) = tree.entry_map().get(rel.as_str()) {
                return Ok(e.artifact_id);
            }
        }
        if let Some(ws) = self.index.get_working_stat(&rel)? {
            return Ok(ws.artifact_id);
        }
        Err(TalosError::ObjectNotFound(target.to_string()))
    }
}
