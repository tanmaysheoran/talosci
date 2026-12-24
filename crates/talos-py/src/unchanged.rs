use super::*;

#[pymethods]
impl NativeRepo {
    fn _observe_remote_tip_json(&self, remote: &str, branch: &str) -> PyResult<String> {
        self.call_json(|repo| repo.observe_remote_tip(remote, branch))
    }

    #[pyo3(signature = (remote, url, branch, expected, observed))]
    fn _compare_remote_tip_json(
        &self,
        remote: &str,
        url: &str,
        branch: &str,
        expected: Option<&str>,
        observed: &str,
    ) -> PyResult<String> {
        let expected = expected.map(parse_hash).transpose()?;
        let observed = parse_hash(observed)?;
        self.call_json(|repo| {
            repo.compare_remote_tip(remote, url, branch, expected.as_ref(), &observed)
        })
    }
}
