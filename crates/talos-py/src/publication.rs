use super::*;

#[pymethods]
impl NativeRepo {
    fn _preflight_publication_json(&self, py: Python<'_>, target: &str) -> PyResult<String> {
        let preflight = py
            .allow_threads(|| self.guard().map(|repo| repo.preflight_publication(target)))?
            .map_err(repo_err)?;
        json(&preflight)
    }
}

pyo3::create_exception!(talos_ci._native, PublicationAuditError, PyRuntimeError);
pyo3::create_exception!(talos_ci._native, PublicationLockError, PyRuntimeError);

fn published(result: talos_core::Result<talos_core::repo::HostedPublication>) -> PyResult<bool> {
    use talos_core::repo::HostedPublication;

    match result {
        Ok(HostedPublication::Published) => Ok(true),
        Ok(HostedPublication::Stale) => Ok(false),
        Ok(HostedPublication::AuditPending(error)) => {
            Err(PublicationAuditError::new_err(error.to_string()))
        }
        Err(error @ talos_core::TalosError::PathLocked { .. }) => {
            Err(PublicationLockError::new_err(error.to_string()))
        }
        Err(error) => Err(repo_err(error)),
    }
}

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (branch, expected, target, actor, force_with_lease))]
    fn _publish_hosted_branch(
        &self,
        py: Python<'_>,
        branch: &str,
        expected: Option<&str>,
        target: &str,
        actor: &str,
        force_with_lease: bool,
    ) -> PyResult<bool> {
        let old = expected.map(parse_hash).transpose()?;
        let new = parse_hash(target)?;
        published(py.allow_threads(|| {
            self.guard().map(|repo| {
                repo.publish_hosted_branch(branch, old.as_ref(), &new, actor, force_with_lease)
            })
        })?)
    }

    fn _publish_hosted_tag(&self, py: Python<'_>, tag: &str) -> PyResult<bool> {
        let parsed = serde_json::from_str(tag).map_err(to_py_err)?;
        published(py.allow_threads(|| self.guard().map(|repo| repo.publish_hosted_tag(&parsed)))?)
    }
}
