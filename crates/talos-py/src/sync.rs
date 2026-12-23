use super::*;

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (name, url, endpoint=None, region=None))]
    fn remote_add_json(
        &self,
        name: &str,
        url: &str,
        endpoint: Option<String>,
        region: Option<String>,
    ) -> PyResult<String> {
        self.call_json(|r| r.remote_add(name, url, endpoint, region))
    }

    fn remote_remove(&self, name: &str) -> PyResult<bool> {
        self.call(|r| r.remote_remove(name))
    }

    fn remote_list_json(&self) -> PyResult<String> {
        json(&self.guard()?.remote_list())
    }

    #[pyo3(signature = (remote_name, branch=None, expected_lease=None, destination=None))]
    fn push_local_remote_json(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        expected_lease: Option<&str>,
        destination: Option<&str>,
    ) -> PyResult<String> {
        let lease = expected_lease.map(parse_hash).transpose()?;
        self.call_json(|r| r.push_local_branch(remote_name, branch, destination, lease.as_ref()))
    }

    #[pyo3(signature = (remote_name, branch=None, lazy=false))]
    fn pull_local_remote_json(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        lazy: bool,
    ) -> PyResult<String> {
        self.call_json(|r| r.pull_local_remote(remote_name, branch, lazy))
    }

    #[staticmethod]
    #[pyo3(signature = (source_url, dest, branch="main", lazy=false))]
    fn clone_local_remote_json(
        source_url: &str,
        dest: &str,
        branch: &str,
        lazy: bool,
    ) -> PyResult<String> {
        let (_repo, rep) =
            TalosRepo::clone_local_remote(source_url, dest, branch, lazy).map_err(repo_err)?;
        json(&rep)
    }

    fn collect_sync_inventory_json(&self, rev: &str) -> PyResult<String> {
        self.call_json(|r| r.collect_sync_inventory(rev))
    }

    fn has_raw_blob(&self, kind: &str, hash_hex: &str) -> PyResult<bool> {
        let h = parse_hash(hash_hex)?;
        self.call(|r| r.has_raw_blob(kind, &h))
    }

    fn export_raw_blob<'py>(
        &self,
        py: Python<'py>,
        kind: &str,
        hash_hex: &str,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let h = parse_hash(hash_hex)?;
        Ok(PyBytes::new(
            py,
            &self.call(|r| r.export_raw_blob(kind, &h))?,
        ))
    }

    fn import_raw_blob(&self, kind: &str, hash_hex: &str, data: &[u8]) -> PyResult<()> {
        let h = parse_hash(hash_hex)?;
        self.call(|r| r.import_raw_blob(kind, &h, data))
    }

    fn _confirm_raw_blobs(&self, kind: &str, hash_ids: Vec<String>) -> PyResult<()> {
        let ids = hash_ids
            .iter()
            .map(|id| parse_hash(id))
            .collect::<PyResult<Vec<_>>>()?;
        self.call(|r| r.confirm_raw_blobs(kind, &ids))
    }

    fn index_imported_snapshot(&self, snap_hex: &str) -> PyResult<()> {
        let h = parse_hash(snap_hex)?;
        self.call(|r| r.index_imported_snapshot(&h))
    }

    fn index_imported_derivation(&self, deriv_hex: &str) -> PyResult<()> {
        let h = parse_hash(deriv_hex)?;
        self.call(|r| r.index_imported_derivation(&h))
    }

    fn set_branch_ref(&self, branch: &str, snap_hex: &str) -> PyResult<()> {
        let h = parse_hash(snap_hex)?;
        self.call(|r| r.set_branch_ref(branch, &h))
    }

    fn set_remote_ref(&self, remote: &str, branch: &str, snap_hex: &str) -> PyResult<()> {
        let h = parse_hash(snap_hex)?;
        self.call(|r| r.set_remote_ref(remote, branch, &h))
    }

    fn get_ref(&self, ref_name: &str) -> PyResult<Option<String>> {
        Ok(self.call(|r| r.get_ref(ref_name))?.map(|h| h.to_hex()))
    }

    fn is_ancestor(&self, ancestor_hex: &str, descendant_hex: &str) -> PyResult<bool> {
        let (a, d) = (parse_hash(ancestor_hex)?, parse_hash(descendant_hex)?);
        self.call(|r| r.is_ancestor(&a, &d))
    }

    #[pyo3(signature = (actor_id, branch, old_tip, new_tip))]
    fn record_push(
        &self,
        actor_id: &str,
        branch: &str,
        old_tip: Option<&str>,
        new_tip: &str,
    ) -> PyResult<()> {
        self.call(|r| r.record_push(actor_id, branch, old_tip, new_tip))
    }

    #[pyo3(signature = (branch, expected_old, new, actor=None, operation="branch_update"))]
    fn compare_and_swap_branch(
        &self,
        branch: &str,
        expected_old: Option<&str>,
        new: &str,
        actor: Option<&str>,
        operation: &str,
    ) -> PyResult<bool> {
        let old = expected_old.map(parse_hash).transpose()?;
        let new = parse_hash(new)?;
        self.call(|r| r.compare_and_swap_branch_as(branch, old.as_ref(), &new, actor, operation))
    }

    fn check_remote_allowed(&self, url: &str) -> PyResult<()> {
        self.call(|r| r.check_remote_allowed(url))
    }
}
