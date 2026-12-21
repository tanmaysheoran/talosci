use super::*;

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (remote_name, branch=None, lazy=false))]
    fn fetch_local_remote_json(
        &self,
        remote_name: &str,
        branch: Option<&str>,
        lazy: bool,
    ) -> PyResult<String> {
        self.call_json(|r| r.fetch_local_remote(remote_name, branch, lazy))
    }

    fn list_local_remote_refs_json(&self, remote_name: &str) -> PyResult<String> {
        self.call_json(|r| r.list_local_remote_refs(remote_name))
    }

    fn remote_tracking_refs_json(&self, remote_name: &str) -> PyResult<String> {
        self.call_json(|r| r.remote_tracking_refs(remote_name))
    }

    fn delete_remote_ref(&self, remote_name: &str, branch: &str, expected: &str) -> PyResult<bool> {
        let h = parse_hash(expected)?;
        self.call(|r| r.delete_remote_ref(remote_name, branch, &h))
    }

    #[pyo3(signature = (remote_name, branch, expected, target))]
    fn record_remote_ref(
        &self,
        remote_name: &str,
        branch: &str,
        expected: Option<&str>,
        target: &str,
    ) -> PyResult<bool> {
        let old = expected.map(parse_hash).transpose()?;
        let new = parse_hash(target)?;
        self.call(|r| r.record_remote_ref(remote_name, branch, old.as_ref(), &new))
    }

    fn compare_and_swap_branch_with_lease(
        &self,
        branch: &str,
        previous: &str,
        target: &str,
        actor: &str,
    ) -> PyResult<bool> {
        let old = parse_hash(previous)?;
        let new = parse_hash(target)?;
        self.call(|r| r.compare_and_swap_branch_with_lease(branch, &old, &new, actor))
    }

    #[pyo3(signature = (branch, target, lazy=false, force=false))]
    fn integrate_fast_forward(
        &self,
        branch: &str,
        target: &str,
        lazy: bool,
        force: bool,
    ) -> PyResult<String> {
        let id = parse_hash(target)?;
        self.call_hex(|r| r.integrate_fast_forward_with_force(branch, id, lazy, force))
    }

    fn import_remote_tag(&self, tag: &str) -> PyResult<()> {
        let parsed = serde_json::from_str(tag).map_err(to_py_err)?;
        self.call(|r| r.import_remote_tag(&parsed))
    }

    fn get_local_remote_tag_json(&self, remote: &str, name: &str) -> PyResult<String> {
        self.call_json(|r| r.get_local_remote_tag(remote, name))
    }

    fn push_local_remote_tag_json(&self, remote: &str, name: &str) -> PyResult<String> {
        self.call_json(|r| r.push_local_remote_tag(remote, name))
    }

    fn fetch_local_remote_tag_json(
        &self,
        remote: &str,
        name: &str,
        lazy: bool,
    ) -> PyResult<String> {
        self.call_json(|r| r.fetch_local_remote_tag(remote, name, lazy))
    }

    fn pin_gc(&self, owner: &str, kind: &str, id: &str) -> PyResult<()> {
        use talos_core::index::GcPinKind::*;
        let kind = match kind {
            "workspace" => Workspace,
            "snapshot" => Snapshot,
            "artifact" => Artifact,
            "derivation" => Derivation,
            "chunk" => Chunk,
            _ => return Err(to_py_err("unknown GC pin kind")),
        };
        let hash = parse_hash(id)?;
        self.call(|r| r.pin_gc(owner, kind, &hash))
    }

    fn unpin_gc(&self, owner: &str) -> PyResult<()> {
        self.call(|r| r.unpin_gc(owner))
    }
}
