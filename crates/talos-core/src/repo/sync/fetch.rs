use super::*;
use crate::cas::durability::{checkpoint, Event};
use crate::index::TagInfo;
use crate::remote::{download_revision, fetch_from_backend, push_branch, upload_inventory};

impl TalosRepo {
    pub(crate) fn sync_write_lock(&self) -> Result<File> {
        self.write_lock()
    }

    pub(in crate::repo) fn native_remote_backend(
        &self,
        remote_name: &str,
        create: bool,
    ) -> Result<Box<dyn RemoteBackend>> {
        let spec = self.get_remote(remote_name)?;
        self.check_remote_allowed(&spec.url)?;
        if spec.url.starts_with("ssh://") {
            return Ok(Box::new(crate::remote::SshRemote::open(&spec.url)?));
        }
        if is_network_url(&spec.url) {
            return Err(TalosError::InvalidOperation(format!(
                "remote '{remote_name}' uses network URL '{}'; use a network sync driver",
                spec.url
            )));
        }
        let root = strip_file_url(&spec.url);
        if create {
            Ok(Box::new(LocalFsRemote::open_or_create(root)?))
        } else {
            Ok(Box::new(LocalFsRemote::open(root)))
        }
    }

    /// Fetch from a configured filesystem remote without updating the working tree or local branches.
    pub fn fetch_local_remote(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        lazy: bool,
    ) -> Result<SyncReport> {
        let target = match branch {
            Some(name) => name.to_owned(),
            None => self.read_head()?.0.unwrap_or_else(|| "main".into()),
        };
        fetch_from_backend(
            self,
            &*self.native_remote_backend(remote_name, false)?,
            remote_name,
            &target,
            lazy,
        )
    }

    /// Discover branch and tag references on a configured filesystem remote.
    pub fn list_local_remote_refs(&self, remote_name: &str) -> Result<BTreeMap<String, Hash>> {
        self.native_remote_backend(remote_name, false)?.list_refs()
    }

    pub fn remote_tracking_refs(&self, remote_name: &str) -> Result<BTreeMap<String, Hash>> {
        let prefix = format!("refs/remotes/{remote_name}/");
        Ok(self
            .index
            .list_refs(Some(&prefix))?
            .into_iter()
            .map(|row| (row.name[prefix.len()..].to_owned(), row.target_snapshot_id))
            .collect())
    }

    pub fn delete_remote_ref(
        &self,
        remote_name: &str,
        branch: &str,
        expected: &Hash,
    ) -> Result<bool> {
        let changed = self.index.delete_ref_logged(
            &format!("refs/remotes/{remote_name}/{branch}"),
            Some(*expected),
            &self.effective_author(),
            "remote_tracking_prune",
            "remote no longer advertises this branch",
        )?;
        self.flush_pending_ref_audit()?;
        Ok(changed)
    }

    pub fn record_remote_ref(
        &self,
        remote_name: &str,
        branch: &str,
        expected: Option<&Hash>,
        target: &Hash,
    ) -> Result<bool> {
        let _guard = self.write_lock()?;
        self.record_tracking_ref(remote_name, branch, expected, target, &Proven::default())
    }

    pub(crate) fn record_tracking_ref(
        &self,
        remote_name: &str,
        branch: &str,
        expected: Option<&Hash>,
        target: &Hash,
        proven: &Proven,
    ) -> Result<bool> {
        self.confirm_beyond(target, proven)?;
        let changed = self.index.compare_and_swap_ref_logged(
            &format!("refs/remotes/{remote_name}/{branch}"),
            expected,
            target,
            &self.effective_author(),
            "remote_tracking_update",
            "",
        )?;
        checkpoint(Event::TrackingUpdated, &self.common_dir.join(INDEX_FILE))?;
        self.flush_pending_ref_audit()?;
        Ok(changed)
    }

    fn confirm_beyond(&self, target: &Hash, proven: &Proven) -> Result<()> {
        let mut graph = Confirmation::new(self, Scope::Tracking)?.beyond(proven);
        graph.snapshot(target)?;
        graph.finish()
    }

    pub fn push_local_remote_with_lease(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        lease: Option<&Hash>,
    ) -> Result<SyncReport> {
        self.push_local_branch(remote_name, branch, None, lease)
    }

    pub fn push_local_branch(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        destination: Option<&str>,
        lease: Option<&Hash>,
    ) -> Result<SyncReport> {
        let backend = self.native_remote_backend(remote_name, true)?;
        let target = match branch {
            Some(name) => name.to_owned(),
            None => self.read_head()?.0.unwrap_or_else(|| "main".into()),
        };
        push_branch(
            self,
            &*backend,
            remote_name,
            &target,
            destination.unwrap_or(&target),
            lease,
        )
    }

    pub fn compare_and_swap_branch_with_lease(
        &self,
        branch: &str,
        expected: &Hash,
        target: &Hash,
        actor: &str,
    ) -> Result<bool> {
        if matches!(branch, "main" | "master") {
            return Err(TalosError::InvalidOperation(format!(
                "branch '{branch}' is protected"
            )));
        }
        let _guard = self.write_lock()?;
        self.ensure_branch_available(branch)?;
        self.confirm_snapshot(target, Scope::Local)?;
        let changed = self.replace_leased_branch(branch, expected, target, actor)?;
        self.flush_pending_ref_audit()?;
        Ok(changed)
    }

    pub(super) fn replace_leased_branch(
        &self,
        branch: &str,
        expected: &Hash,
        target: &Hash,
        actor: &str,
    ) -> Result<bool> {
        let changed = self.index.compare_and_swap_ref_logged(
            &format!("refs/heads/{branch}"),
            Some(expected),
            target,
            actor,
            "remote_force_with_lease",
            "force-with-lease",
        )?;
        if changed && expected != target {
            let tree_changed = match (
                self.objects.get::<Snapshot>(expected),
                self.objects.get::<Snapshot>(target),
            ) {
                (Ok(old_snap), Ok(new_snap)) => old_snap.tree_id != new_snap.tree_id,
                _ => true,
            };
            self.record_rewrite(
                *expected,
                *target,
                actor,
                "force-with-lease",
                tree_changed,
                &Utc::now().to_rfc3339(),
            )?;
        }
        Ok(changed)
    }

    pub fn import_remote_tag(&self, tag: &TagInfo) -> Result<()> {
        let _guard = self.write_lock()?;
        self.confirm_snapshot(&tag.target, Scope::Tracking)?;
        self.index.import_tag(tag, &self.effective_author())?;
        self.flush_pending_ref_audit()
    }

    pub fn get_local_remote_tag(&self, remote_name: &str, name: &str) -> Result<Option<TagInfo>> {
        self.native_remote_backend(remote_name, false)?
            .get_tag(name)
    }

    pub fn push_local_remote_tag(&self, remote_name: &str, name: &str) -> Result<SyncReport> {
        let _guard = self.write_lock()?;
        let backend = self.native_remote_backend(remote_name, true)?;
        let tag = self
            .tag_list()?
            .into_iter()
            .find(|tag| tag.name == name)
            .ok_or_else(|| TalosError::RefNotFound(name.into()))?;
        let inventory = self.collect_sync_inventory(&tag.target.to_hex())?;
        self.validate_snapshot(&tag.target.to_hex(), "push-tag")?;
        let report = upload_inventory(self, &*backend, remote_name, name, &inventory)?;
        backend.put_tag(&tag)?;
        Ok(report)
    }

    pub fn fetch_local_remote_tag(
        &self,
        remote_name: &str,
        name: &str,
        lazy: bool,
    ) -> Result<SyncReport> {
        let _guard = self.write_lock()?;
        let backend = self.native_remote_backend(remote_name, false)?;
        let tag = backend
            .get_tag(name)?
            .ok_or_else(|| TalosError::RefNotFound(name.into()))?;
        let acquired = download_revision(self, &*backend, remote_name, name, tag.target, lazy)?;
        self.confirm_beyond(&tag.target, &acquired.proven)?;
        self.index.import_tag(&tag, &self.effective_author())?;
        self.flush_pending_ref_audit()?;
        Ok(acquired.report)
    }
}
