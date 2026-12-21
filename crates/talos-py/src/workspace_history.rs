use super::*;
use std::fs::File;
use std::path::Path;

#[pyclass]
struct BisectLease {
    _lock: File,
}

#[pymethods]
impl NativeRepo {
    fn artifact_blame_json(&self, path: &str, revision: &str) -> PyResult<String> {
        self.call_json(|repo| repo.artifact_blame(path, revision))
    }

    fn parameter_history_json(&self, path: &str, key: &str, revision: &str) -> PyResult<String> {
        self.call_json(|repo| repo.parameter_history(path, key, revision))
    }

    #[pyo3(signature = (needle, revision, path=None))]
    fn historical_search_json(
        &self,
        needle: &str,
        revision: &str,
        path: Option<&str>,
    ) -> PyResult<String> {
        self.call_json(|repo| repo.historical_search(needle, revision, path))
    }

    fn sparse_patterns(&self) -> PyResult<Vec<String>> {
        self.call(|repo| repo.sparse_patterns())
    }

    fn set_sparse_patterns(&self, patterns: Vec<String>) -> PyResult<()> {
        self.call(|repo| repo.set_sparse_patterns(&patterns))
    }

    fn worktree_list_json(&self) -> PyResult<String> {
        self.call_json(|repo| repo.worktree_list())
    }

    fn worktree_add_json(
        &self,
        path: &str,
        revision: &str,
        detached: bool,
        lazy: bool,
    ) -> PyResult<String> {
        self.call_json(|repo| repo.worktree_add(Path::new(path), revision, detached, lazy))
    }

    fn worktree_remove(&self, path: &str) -> PyResult<()> {
        self.call(|repo| repo.worktree_remove(Path::new(path)))
    }

    #[pyo3(signature = (upstream, onto=None, branch=None))]
    fn graph_rebase_json(
        &self,
        upstream: &str,
        onto: Option<&str>,
        branch: Option<&str>,
    ) -> PyResult<String> {
        self.call_json(|repo| repo.start_graph_rebase(upstream, onto, branch))
    }

    fn bisect_lock(&self) -> PyResult<BisectLease> {
        Ok(BisectLease {
            _lock: self.call(|repo| repo.bisect_lock())?,
        })
    }

    fn bisect_start_json(&self, good: &str, bad: &str, max_runs: usize) -> PyResult<String> {
        self.call_json(|repo| repo.bisect_start(good, bad, max_runs))
    }

    fn bisect_status_json(&self) -> PyResult<String> {
        self.call_json(|repo| repo.bisect_status())
    }

    fn bisect_next_json(&self, runner: &str) -> PyResult<String> {
        let runner = serde_json::from_str(runner).map_err(to_py_err)?;
        self.call_json(|repo| repo.bisect_next(runner))
    }

    fn bisect_result_json(&self, revision: &str, passed: bool) -> PyResult<String> {
        let hash = parse_hash(revision)?;
        self.call_json(|repo| repo.bisect_result(hash, passed))
    }

    fn bisect_materialize(&self, revision: &str, directory: &str) -> PyResult<()> {
        let hash = parse_hash(revision)?;
        self.call(|repo| repo.bisect_materialize(hash, Path::new(directory)))
    }

    fn bisect_reset(&self) -> PyResult<()> {
        self.call(|repo| repo.bisect_reset())
    }
}
