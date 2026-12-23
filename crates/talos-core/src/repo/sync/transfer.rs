use super::*;

impl TalosRepo {
    /// Collect all deduplicated snapshots, objects, layouts, and chunks reachable from `rev`.
    pub fn collect_sync_inventory(&self, rev: &str) -> Result<SyncInventory> {
        let tip = self.resolve_rev(rev)?;
        let promises = self.promises()?;
        let mut visited_snaps: BTreeSet<Hash> = BTreeSet::new();
        let mut snap_queue: Vec<Hash> = vec![tip];
        let mut objects_set: BTreeSet<Hash> = BTreeSet::new();
        let mut layouts_set: BTreeSet<Hash> = BTreeSet::new();
        let mut eager_chunks: BTreeSet<Hash> = BTreeSet::new();
        let mut lazy_chunks: BTreeSet<Hash> = BTreeSet::new();

        while let Some(sid) = snap_queue.pop() {
            if !visited_snaps.insert(sid) {
                continue;
            }
            objects_set.insert(sid);
            let snap: Snapshot = self.objects.get(&sid)?;
            for &p in &snap.parents {
                if promises.parent(&sid, &p) && !self.objects.exists(&p) {
                    return Err(TalosError::InvalidOperation(format!(
                        "complete the shallow history for {sid} before exporting or pushing (fetch --unshallow)"
                    )));
                }
                snap_queue.push(p);
            }

            objects_set.insert(snap.tree_id);
            let tree: Tree = self.objects.get(&snap.tree_id)?;
            for entry in &tree.entries {
                objects_set.insert(entry.artifact_id);
                let art: Artifact = self.objects.get(&entry.artifact_id)?;
                layouts_set.insert(art.content_hash);
                let layout = self.load_layout(&art.content_hash)?;
                for ch in layout.referenced_chunks() {
                    if entry.hydration == Hydration::Lazy {
                        lazy_chunks.insert(ch);
                    } else {
                        eager_chunks.insert(ch);
                    }
                }
            }

            for did in &snap.derivations {
                objects_set.insert(*did);
                let d: Derivation = self.objects.get(did)?;
                for aid in d.inputs.values().chain(d.outputs.values()) {
                    objects_set.insert(*aid);
                    let art: Artifact = self.objects.get(aid)?;
                    layouts_set.insert(art.content_hash);
                    let layout = self.load_layout(&art.content_hash)?;
                    eager_chunks.extend(layout.referenced_chunks());
                }
            }
        }

        let mut all_chunks = eager_chunks.clone();
        all_chunks.extend(lazy_chunks.iter().copied());
        let only_lazy: Vec<Hash> = lazy_chunks
            .into_iter()
            .filter(|c| !eager_chunks.contains(c))
            .collect();

        Ok(SyncInventory {
            snapshot_id: tip,
            snapshots: visited_snaps.into_iter().collect(),
            objects: objects_set.into_iter().collect(),
            layouts: layouts_set.into_iter().collect(),
            chunks: all_chunks.into_iter().collect(),
            lazy_chunks: only_lazy,
        })
    }

    pub fn has_raw_blob(&self, kind: &str, h: &Hash) -> Result<bool> {
        match kind {
            "chunk" => Ok(self.chunks.exists(h)),
            "object" => Ok(self.objects.exists(h)),
            "layout" => Ok(self.index.get_layout(h)?.is_some()),
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }

    pub fn export_raw_blob(&self, kind: &str, h: &Hash) -> Result<Vec<u8>> {
        match kind {
            "chunk" => self.chunks.get_framed(h),
            "object" => {
                let p = self.objects.object_path(h);
                if !p.exists() {
                    return Err(TalosError::ObjectNotFound(h.to_hex()));
                }
                Ok(fs::read(p)?)
            }
            "layout" => {
                let row = self
                    .index
                    .get_layout(h)?
                    .ok_or_else(|| TalosError::LayoutNotFound(h.to_hex()))?;
                let p = self.objects.object_path(&row.layout_id);
                Ok(fs::read(p)?)
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }

    pub fn import_raw_blob(&self, kind: &str, h: &Hash, bytes: &[u8]) -> Result<()> {
        match kind {
            "chunk" => self.chunks.put_framed_verified(h, bytes),
            "object" => {
                let actual = Hash::of_bytes(bytes);
                if actual != *h {
                    return Err(TalosError::ChunkCorrupted {
                        expected: h.to_hex(),
                        actual: actual.to_hex(),
                    });
                }
                let p = self.objects.object_path(h);
                if !p.exists() {
                    atomic_write(&p, bytes)?;
                }
                Ok(())
            }
            "layout" => {
                let layout: Layout = serde_json::from_slice(bytes)?;
                if layout.content_hash != *h {
                    return Err(TalosError::ContentHashMismatch {
                        expected: h.to_hex(),
                        actual: layout.content_hash.to_hex(),
                    });
                }
                layout.validate()?;
                if self.reusable_layout(h, layout.size_bytes)?.is_some() {
                    return Ok(());
                }
                let layout_id = self.objects.put(&layout)?;
                self.index.upsert_layout(
                    &layout.content_hash,
                    layout.encoding_name(),
                    &layout_id,
                    None,
                )?;
                Ok(())
            }
            _ => Err(TalosError::InvalidOperation(format!(
                "unknown blob kind '{kind}'"
            ))),
        }
    }

    pub fn index_imported_snapshot(&self, snap_id: &Hash) -> Result<()> {
        let snap: Snapshot = self.objects.get(snap_id)?;
        self.index.insert_snapshot(snap_id, &snap)
    }

    pub fn index_imported_derivation(&self, deriv_id: &Hash) -> Result<()> {
        let deriv: Derivation = self.objects.get(deriv_id)?;
        self.index.upsert_derivation(deriv_id, &deriv)
    }

    pub fn set_branch_ref(&self, branch: &str, snap_id: &Hash) -> Result<()> {
        let clean = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        self.index.set_ref(&format!("refs/heads/{clean}"), snap_id)
    }

    pub fn set_remote_ref(&self, remote: &str, branch: &str, snap_id: &Hash) -> Result<()> {
        let clean = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        self.index
            .set_ref(&format!("refs/remotes/{remote}/{clean}"), snap_id)
    }

    pub fn get_ref(&self, ref_name: &str) -> Result<Option<Hash>> {
        self.index.get_ref(ref_name)
    }

    pub fn is_ancestor(&self, ancestor: &Hash, descendant: &Hash) -> Result<bool> {
        if ancestor == descendant {
            return Ok(true);
        }
        Ok(self.ancestor_distances(*descendant)?.contains_key(ancestor))
    }

    pub fn compare_and_swap_branch(
        &self,
        branch: &str,
        expected: Option<&Hash>,
        target: &Hash,
    ) -> Result<bool> {
        self.compare_and_swap_branch_as(branch, expected, target, None, "branch_update")
    }

    pub fn compare_and_swap_branch_as(
        &self,
        branch: &str,
        expected: Option<&Hash>,
        target: &Hash,
        actor: Option<&str>,
        operation: &str,
    ) -> Result<bool> {
        let _guard = self.write_lock()?;
        let clean = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        let fallback;
        let who = match actor {
            Some(name) => name,
            None => {
                fallback = self.effective_author();
                &fallback
            }
        };
        let changed = self.index.compare_and_swap_ref_logged(
            &format!("refs/heads/{clean}"),
            expected,
            target,
            who,
            operation,
            "",
        )?;
        self.flush_pending_ref_audit()?;
        Ok(changed)
    }
}
