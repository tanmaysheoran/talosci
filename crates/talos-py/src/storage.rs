use super::*;
use talos_core::repo::config::GpuBackend;

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (dry_run=false, extra_roots=None, prune_now=false, confirmed=false))]
    fn gc_json(
        &self,
        py: Python<'_>,
        dry_run: bool,
        extra_roots: Option<Vec<String>>,
        prune_now: bool,
        confirmed: bool,
    ) -> PyResult<String> {
        let roots: Vec<Hash> = extra_roots
            .unwrap_or_default()
            .into_iter()
            .map(|s| parse_hash(&s))
            .collect::<PyResult<_>>()?;
        py.allow_threads(|| {
            self.call_json(|r| r.gc_with_options(dry_run, prune_now, confirmed, &roots))
        })
    }

    fn mesh_inspect_json(&self, path_or_hash: &str) -> PyResult<String> {
        self.call_json(|r| r.mesh_inspect(path_or_hash))
    }

    fn mesh_verify_json(&self, path_or_hash: &str) -> PyResult<String> {
        self.call_json(|r| r.mesh_verify(path_or_hash))
    }

    #[pyo3(signature = (path_or_hash, max_triangles=50000))]
    fn mesh_preview_json(&self, path_or_hash: &str, max_triangles: u32) -> PyResult<String> {
        self.call_json(|r| r.mesh_preview(path_or_hash, max_triangles))
    }

    #[pyo3(signature = (path, rev="HEAD"))]
    fn inspect_format_json(&self, py: Python<'_>, path: &str, rev: &str) -> PyResult<String> {
        py.allow_threads(|| {
            let limits = talos_core::formats::Limits::default();
            let source = self.call(|r| r.load_inspection_source(rev, path, &limits))?;
            json(&source.inspect())
        })
    }

    fn audit_verify_json(&self) -> PyResult<String> {
        self.call_json(|r| r.audit_verify())
    }

    #[pyo3(signature = (actor_type=None, limit=100))]
    fn audit_summary_json(&self, actor_type: Option<&str>, limit: usize) -> PyResult<String> {
        self.call_json(|r| r.audit_summary(actor_type, limit))
    }

    #[pyo3(signature = (key, global_only=false))]
    fn config_get(&self, key: &str, global_only: bool) -> PyResult<Option<String>> {
        self.call(|r| r.config_get(key, global_only))
    }

    fn set_gpu_preference(&self, enabled: bool) -> PyResult<()> {
        self.guard()?.set_gpu_preference(enabled);
        Ok(())
    }

    fn local_gpu_preference(&self) -> PyResult<Option<bool>> {
        Ok(self.guard()?.config().compute.gpu)
    }

    fn local_gpu_backend(&self) -> PyResult<Option<String>> {
        Ok(self
            .guard()?
            .config()
            .compute
            .backend
            .map(|backend| backend.as_str().to_owned()))
    }

    #[pyo3(signature = (gpu, ugrid, polymesh))]
    fn configure_mesh(&self, gpu: Option<bool>, ugrid: bool, polymesh: bool) -> PyResult<()> {
        self.call(|r| r.configure_mesh(gpu, ugrid, polymesh))
    }

    #[pyo3(signature = (gpu, ugrid, polymesh, backend))]
    fn configure_mesh_backend(
        &self,
        gpu: Option<bool>,
        ugrid: bool,
        polymesh: bool,
        backend: Option<&str>,
    ) -> PyResult<()> {
        let backend = backend
            .map(GpuBackend::parse)
            .transpose()
            .map_err(|err| PyValueError::new_err(err.to_string()))?;
        self.call(|r| r.configure_mesh_backend(gpu, ugrid, polymesh, backend))
    }

    #[pyo3(signature = (key, value, global=false))]
    fn config_set(&self, key: &str, value: &str, global: bool) -> PyResult<()> {
        self.call(|r| r.config_set(key, value, global))
    }

    #[pyo3(signature = (key, global=false))]
    fn config_unset(&self, key: &str, global: bool) -> PyResult<bool> {
        self.call(|r| r.config_unset(key, global))
    }

    #[pyo3(signature = (global_only=false))]
    fn config_list_json(&self, global_only: bool) -> PyResult<String> {
        self.call_json(|r| r.config_list(global_only))
    }

    fn effective_author(&self) -> PyResult<String> {
        Ok(self.guard()?.effective_author())
    }

    fn has_explicit_identity(&self) -> PyResult<bool> {
        Ok(self.guard()?.has_explicit_identity())
    }

    fn record_run(
        &self,
        actor_type: &str,
        actor_id: &str,
        snapshot_id: &str,
        summary: &str,
    ) -> PyResult<()> {
        self.call(|r| r.record_run(actor_type, actor_id, snapshot_id, summary))
    }

    fn backup_workspace_index(&self, path: &str) -> PyResult<()> {
        self.call(|r| r.index().backup_for_workspace(std::path::Path::new(path)))
    }

    fn audit_usage_json(&self) -> PyResult<String> {
        self.call_json(|r| r.audit_usage())
    }
}
