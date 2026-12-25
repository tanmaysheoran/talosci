use super::*;

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (message, author=None, actor_type="human", derivations=vec![], gate_summary_json=None, tags=vec![]))]
    fn commit(
        &self,
        py: Python<'_>,
        message: &str,
        author: Option<&str>,
        actor_type: &str,
        derivations: Vec<String>,
        gate_summary_json: Option<&str>,
        tags: Vec<String>,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            let at = match actor_type {
                "ci" => ActorType::Ci,
                "agent" => ActorType::Agent,
                _ => ActorType::Human,
            };
            let deriv_hashes: Vec<Hash> = derivations
                .iter()
                .map(|h| Hash::from_hex(h))
                .collect::<talos_core::Result<Vec<_>>>()
                .map_err(to_py_err)?;
            let gate_summary: Option<GateSummary> = match gate_summary_json {
                Some(j) => Some(serde_json::from_str(j).map_err(to_py_err)?),
                None => None,
            };
            let id = self
                .guard()?
                .commit(message, author, at, deriv_hashes, gate_summary, tags)
                .map_err(to_py_err)?;
            Ok(id.to_hex())
        })
    }

    #[pyo3(signature = (rev=None, limit=20, since=None))]
    fn log_json(&self, rev: Option<&str>, limit: usize, since: Option<&str>) -> PyResult<String> {
        self.call_json(|r| r.log_since(rev, limit, since))
    }

    fn set_author_offset(&self, minutes: i32) -> PyResult<()> {
        self.guard()?.set_author_offset(minutes).map_err(to_py_err)
    }

    fn current_branch(&self) -> PyResult<Option<String>> {
        Ok(self.call(|r| r.read_head())?.0)
    }

    fn branch_list_json(&self) -> PyResult<String> {
        self.call_json(|r| r.branch_list())
    }

    #[pyo3(signature = (name, start_rev=None))]
    fn branch_create(&self, name: &str, start_rev: Option<&str>) -> PyResult<String> {
        self.call_hex(|r| r.branch_create(name, start_rev))
    }

    #[pyo3(signature = (name, force=false))]
    fn branch_delete(&self, name: &str, force: bool) -> PyResult<()> {
        self.call(|r| r.branch_delete_with_force(name, force))
    }

    fn record_derivation_json(&self, derivation_json: &str) -> PyResult<String> {
        let deriv: Derivation = serde_json::from_str(derivation_json).map_err(to_py_err)?;
        self.call_hex(|r| r.record_derivation(&deriv))
    }

    fn lookup_derivation_json(&self, derivation_key: &str) -> PyResult<Option<String>> {
        let key = parse_hash(derivation_key)?;
        match self.call(|r| r.lookup_derivation(&key))? {
            Some((id, deriv)) => Ok(Some(json(
                &serde_json::json!({ "id": id.to_hex(), "derivation": deriv }),
            )?)),
            None => Ok(None),
        }
    }

    fn snapshot_derivations_json(&self, rev: &str) -> PyResult<String> {
        let payload: Vec<_> = self
            .call(|r| r.snapshot_derivations(rev))?
            .into_iter()
            .map(|(id, d)| serde_json::json!({ "id": id.to_hex(), "derivation": d }))
            .collect();
        json(&payload)
    }

    fn snapshot_tree_json(&self, rev: &str) -> PyResult<String> {
        self.call_json(|r| r.snapshot_tree(rev))
    }

    fn get_snapshot_json(&self, rev: &str) -> PyResult<String> {
        let (id, snap) = self.call(|r| r.get_snapshot(rev))?;
        json(&serde_json::json!({ "id": id.to_hex(), "snapshot": snap }))
    }

    fn read_snapshot_file<'py>(
        &self,
        py: Python<'py>,
        rev: &str,
        rel_path: &str,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let bytes = py.allow_threads(|| self.call(|r| r.read_snapshot_file(rev, rel_path)))?;
        Ok(PyBytes::new(py, &bytes))
    }

    #[pyo3(signature = (rev, rel_path, max_triangles=40000))]
    fn mesh_preview_at_rev_json(
        &self,
        py: Python<'_>,
        rev: &str,
        rel_path: &str,
        max_triangles: u32,
    ) -> PyResult<String> {
        py.allow_threads(|| self.call_json(|r| r.mesh_preview_at_rev(rev, rel_path, max_triangles)))
    }

    fn list_all_derivations_json(&self) -> PyResult<String> {
        let payload: Vec<_> = self
            .call(|r| r.list_all_derivations())?
            .into_iter()
            .map(|(id, d)| serde_json::json!({ "id": id.to_hex(), "derivation": d }))
            .collect();
        json(&payload)
    }

    fn lineage_json(&self, target: &str) -> PyResult<String> {
        self.call_json(|r| r.lineage(target))
    }
}
