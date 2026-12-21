use super::*;

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (reference=None, all=false))]
    fn reflog_json(&self, reference: Option<&str>, all: bool) -> PyResult<String> {
        self.call_json(|r| r.reflog(reference, all))
    }

    fn branch_rename(&self, old: &str, new: &str) -> PyResult<String> {
        self.call_hex(|r| r.branch_rename(old, new))
    }

    fn branch_set_upstream(&self, branch: &str, remote: &str, remote_branch: &str) -> PyResult<()> {
        self.call(|r| r.branch_set_upstream(branch, remote, remote_branch))
    }

    fn branch_unset_upstream(&self, branch: &str) -> PyResult<bool> {
        self.call(|r| r.branch_unset_upstream(branch))
    }

    fn branch_tracking_json(&self, branch: &str) -> PyResult<String> {
        self.call_json(|r| r.branch_tracking(branch))
    }

    fn branch_upstream_json(&self, branch: &str) -> PyResult<String> {
        self.call_json(|r| r.branch_upstream(branch))
    }

    fn remote_branches_json(&self) -> PyResult<String> {
        self.call_json(|r| r.remote_branch_list())
    }

    #[pyo3(signature = (name, start_rev=None, message=None, actor=None))]
    fn tag_create(
        &self,
        name: &str,
        start_rev: Option<&str>,
        message: Option<&str>,
        actor: Option<&str>,
    ) -> PyResult<String> {
        self.call_hex(|r| r.tag_create_as(name, start_rev, message, actor))
    }

    fn tag_delete(&self, name: &str) -> PyResult<()> {
        self.call(|r| r.tag_delete(name))
    }

    fn tag_list_json(&self) -> PyResult<String> {
        self.call_json(|r| r.tag_list())
    }

    fn finish_merge_json(&self, abort: bool) -> PyResult<String> {
        self.call_json(|r| r.finish_merge(abort))
    }

    #[pyo3(signature = (rev, strategy, author=None))]
    fn merge_strategy_json(
        &self,
        rev: &str,
        strategy: &str,
        author: Option<&str>,
    ) -> PyResult<String> {
        self.call_json(|r| r.merge_strategy(rev, author, strategy))
    }

    fn resolve_rev(&self, rev: &str) -> PyResult<String> {
        self.call_hex(|r| r.resolve_rev(rev))
    }
}
