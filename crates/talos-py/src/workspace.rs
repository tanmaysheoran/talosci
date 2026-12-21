use super::*;

#[pymethods]
impl NativeRepo {
    #[staticmethod]
    #[pyo3(signature = (root, offline=false))]
    fn init(root: &str, offline: bool) -> PyResult<Self> {
        Ok(Self {
            inner: Mutex::new(TalosRepo::init(root, offline).map_err(to_py_err)?),
        })
    }

    #[staticmethod]
    fn open(path: &str) -> PyResult<Self> {
        Ok(Self {
            inner: Mutex::new(TalosRepo::open(path).map_err(to_py_err)?),
        })
    }

    fn root(&self) -> PyResult<String> {
        Ok(self.guard()?.root().to_string_lossy().to_string())
    }

    fn status_json(&self) -> PyResult<String> {
        self.call_json(|r| r.status())
    }

    #[pyo3(signature = (paths, lazy=false, force_raw_cdc=false))]
    fn add_json(
        &self,
        py: Python<'_>,
        paths: Vec<String>,
        lazy: bool,
        force_raw_cdc: bool,
    ) -> PyResult<String> {
        let opts = AddOptions {
            lazy,
            force_raw_cdc,
            codec_override: None,
        };
        py.allow_threads(|| self.call_json(|r| r.add(&paths, &opts)))
    }

    fn ingest_file_json(&self, py: Python<'_>, rel_path: &str) -> PyResult<String> {
        py.allow_threads(|| self.call_json(|r| r.ingest_workspace_file(rel_path)))
    }

    fn ingest_bytes_json(&self, py: Python<'_>, rel_path: &str, data: &[u8]) -> PyResult<String> {
        py.allow_threads(|| self.call_json(|r| r.ingest_bytes(rel_path, data)))
    }

    fn read_artifact<'py>(
        &self,
        py: Python<'py>,
        artifact_id: &str,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let h = parse_hash(artifact_id)?;
        let bytes = py.allow_threads(|| self.call(|r| r.read_artifact_bytes(&h)))?;
        Ok(PyBytes::new(py, &bytes))
    }

    fn materialize_artifact(
        &self,
        py: Python<'_>,
        artifact_id: &str,
        rel_path: &str,
    ) -> PyResult<()> {
        let h = parse_hash(artifact_id)?;
        py.allow_threads(|| self.call(|r| r.materialize_artifact_to_path(&h, rel_path)))
    }

    fn get_artifact_json(&self, artifact_id: &str) -> PyResult<String> {
        let h = parse_hash(artifact_id)?;
        self.call_json(|r| r.get_artifact(&h))
    }

    #[pyo3(signature = (target_ref, lazy=false, force=false))]
    fn checkout(&self, target_ref: &str, lazy: bool, force: bool) -> PyResult<String> {
        self.call_hex(|r| r.checkout(target_ref, lazy, force))
    }

    fn hydrate_json(&self, paths: Vec<String>) -> PyResult<String> {
        self.call_json(|r| r.hydrate(&paths))
    }

    fn resolve(&self, path: &str, side: &str) -> PyResult<()> {
        self.call(|r| r.resolve(path, side))
    }

    #[pyo3(signature = (path, owner=None, reason=""))]
    fn lock_json(&self, path: &str, owner: Option<&str>, reason: &str) -> PyResult<String> {
        self.call_json(|r| r.lock(path, owner, reason))
    }

    #[pyo3(signature = (path, force=false))]
    fn unlock(&self, path: &str, force: bool) -> PyResult<()> {
        self.call(|r| r.unlock(path, force))
    }
}
