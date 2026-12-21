use super::*;

#[pymethods]
impl NativeRepo {
    fn unstage(&self, paths: Vec<String>) -> PyResult<()> {
        self.call(|r| r.unstage(&paths))
    }

    #[pyo3(signature = (paths, source, staged))]
    fn restore(&self, paths: Vec<String>, source: Option<&str>, staged: bool) -> PyResult<()> {
        self.call(|r| r.restore(&paths, source, staged))
    }

    fn reset(&self, rev: &str, mode: &str) -> PyResult<String> {
        self.call_hex(|r| r.reset(rev, mode))
    }

    fn remove_file(&self, path: &str, cached: bool) -> PyResult<()> {
        self.call(|r| r.remove_file(path, cached))
    }

    fn move_file(&self, path: &str, destination: &str) -> PyResult<()> {
        self.call(|r| r.move_file(path, destination))
    }

    fn hunks_json(&self, path: &str, split: bool) -> PyResult<String> {
        self.call_json(|r| r.hunks(path, split))
    }

    fn stage_hunks(&self, path: &str, ids: Vec<String>, split: bool) -> PyResult<()> {
        self.call(|r| r.stage_hunks(path, &ids, split))
    }

    #[pyo3(signature = (base, head, staged, paths, heatmap))]
    fn compare_json(
        &self,
        base: Option<&str>,
        head: Option<&str>,
        staged: bool,
        paths: Vec<String>,
        heatmap: bool,
    ) -> PyResult<String> {
        self.call_json(|r| r.compare(base, head, staged, &paths, heatmap))
    }

    fn stash_push(&self, message: &str, untracked: bool) -> PyResult<()> {
        self.call(|r| r.stash_push(message, untracked))
    }

    fn stash_list_json(&self) -> PyResult<String> {
        self.call_json(|r| r.stash_list())
    }

    fn stash_show_json(&self, n: usize) -> PyResult<String> {
        self.call_json(|r| r.stash_show(n))
    }

    fn stash_apply(&self, n: usize, pop: bool, index: bool) -> PyResult<()> {
        self.call(|r| r.stash_apply(n, pop, index))
    }

    #[pyo3(signature = (n=None))]
    fn stash_drop(&self, n: Option<usize>) -> PyResult<()> {
        self.call(|r| r.stash_drop(n))
    }

    #[pyo3(signature = (message=None))]
    fn amend(&self, message: Option<&str>) -> PyResult<String> {
        self.call_hex(|r| r.amend(message))
    }

    fn rewrite_info_json(&self, rev: &str) -> PyResult<String> {
        self.call_json(|r| r.rewrite_info(rev))
    }

    fn replay_range_json(&self, base: &str, tip: &str, rebase: bool) -> PyResult<String> {
        self.call_json(|r| {
            if rebase {
                r.rebase_range(base, tip)
            } else {
                r.linear_range(base, tip)
            }
        })
    }

    #[pyo3(signature = (kind, steps, onto, no_commit, mainline, revision_range=None))]
    fn start_sequence_json(
        &self,
        kind: &str,
        steps: &str,
        onto: Option<&str>,
        no_commit: bool,
        mainline: Option<usize>,
        revision_range: Option<(String, Option<String>)>,
    ) -> PyResult<String> {
        self.call_json(|r| r.start_sequence(kind, steps, onto, no_commit, mainline, revision_range))
    }

    fn resume_sequence_json(&self, kind: &str, action: &str) -> PyResult<String> {
        self.call_json(|r| r.resume_sequence(kind, action))
    }
}
