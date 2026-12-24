use super::*;
use std::path::PathBuf;

#[pyfunction]
pub(super) fn serve_ssh<'py>(
    py: Python<'py>,
    root: &str,
    input: &[u8],
) -> PyResult<Bound<'py, PyBytes>> {
    let output = talos_core::remote::serve_ssh(Path::new(root), input).map_err(repo_err)?;
    Ok(PyBytes::new(py, &output))
}

#[pymethods]
impl NativeRepo {
    #[staticmethod]
    fn fsck_json(path: &str) -> PyResult<String> {
        json(&TalosRepo::fsck(Path::new(path)).map_err(repo_err)?)
    }

    #[staticmethod]
    fn git_import_json(source: &str, destination: &str) -> PyResult<String> {
        json(&TalosRepo::import_git(Path::new(source), Path::new(destination)).map_err(repo_err)?)
    }

    fn git_export_json(&self, destination: &str) -> PyResult<String> {
        self.call_json(|r| r.export_git(Path::new(destination)))
    }

    fn create_bundle(&self, rev: &str, output: &str) -> PyResult<String> {
        self.call_hex(|r| r.create_bundle(rev, Path::new(output)))
    }

    #[staticmethod]
    fn verify_bundle(input: &str) -> PyResult<String> {
        Ok(TalosRepo::verify_bundle(Path::new(input))
            .map_err(repo_err)?
            .to_hex())
    }

    #[staticmethod]
    fn restore_bundle(input: &str, destination: &str) -> PyResult<String> {
        Ok(
            TalosRepo::restore_bundle(Path::new(input), Path::new(destination))
                .map_err(repo_err)?
                .to_hex(),
        )
    }

    fn archive_snapshot(&self, rev: &str, output: &str) -> PyResult<String> {
        self.call_hex(|r| r.archive_snapshot(rev, Path::new(output)))
    }

    fn export_patch(&self, base: &str, target: &str, output: &str) -> PyResult<usize> {
        self.call(|r| r.export_patch(base, target, Path::new(output)))
    }

    fn apply_patch(&self, input: &str) -> PyResult<Vec<String>> {
        self.call(|r| r.apply_patch(Path::new(input)))
    }

    fn approve_extension(&self, kind: &str, selector: &str, executable: &str) -> PyResult<()> {
        self.call(|r| r.approve_extension(kind, selector, Path::new(executable)))
    }

    fn revoke_extension(&self, kind: &str, selector: &str) -> PyResult<()> {
        self.call(|r| r.revoke_extension(kind, selector))
    }

    fn validate_snapshot(&self, rev: &str, phase: &str) -> PyResult<()> {
        self.call(|r| r.validate_snapshot(rev, phase))
    }

    fn sign_release_json(
        &self,
        kind: &str,
        name: &str,
        principal: &str,
        key: &str,
    ) -> PyResult<String> {
        self.call_json(|r| r.sign_release(kind, name, principal, Path::new(key)))
    }

    #[pyo3(signature = (kind, name, record=None))]
    fn verify_release(&self, kind: &str, name: &str, record: Option<&str>) -> PyResult<String> {
        self.call(|r| r.verify_release(kind, name, record.map(Path::new)))
    }

    fn trust_signer(&self, principal: &str, key: &str) -> PyResult<()> {
        self.call(|r| r.trust_signer(principal, Path::new(key)))
    }

    fn untrust_signer(&self, principal: &str) -> PyResult<()> {
        self.call(|r| r.untrust_signer(principal))
    }

    fn pin_submodule(&self, path: &str, source: &str, repo: &str, rev: &str) -> PyResult<String> {
        self.call_hex(|r| r.pin_submodule(path, source, Path::new(repo), rev))
    }

    fn list_submodules_json(&self, rev: &str) -> PyResult<String> {
        self.call_json(|r| r.list_submodules(rev))
    }

    fn restore_submodules(
        &self,
        rev: &str,
        dest: &str,
        sources: BTreeMap<String, PathBuf>,
    ) -> PyResult<Vec<String>> {
        self.call(|r| r.restore_submodules(rev, Path::new(dest), &sources))
    }

    #[staticmethod]
    #[pyo3(signature = (source, dest, branch, depth=None, blobless=false))]
    fn clone_subset_json(
        source: &str,
        dest: &str,
        branch: &str,
        depth: Option<usize>,
        blobless: bool,
    ) -> PyResult<String> {
        json(
            &TalosRepo::clone_subset(source, Path::new(dest), branch, depth, blobless)
                .map_err(repo_err)?,
        )
    }

    #[pyo3(signature = (remote, branch, depth=None, blobless=false, deepen=false))]
    fn fetch_subset_json(
        &self,
        remote: &str,
        branch: &str,
        depth: Option<usize>,
        blobless: bool,
        deepen: bool,
    ) -> PyResult<String> {
        self.call_json(|r| r.fetch_subset(remote, branch, depth, blobless, deepen))
    }
}

#[pyclass(module = "talos_ci._native")]
struct CloneDestination {
    pending: Option<talos_core::repo::HostedClone>,
}

#[pymethods]
impl CloneDestination {
    fn publish(&mut self) -> PyResult<()> {
        self.pending
            .take()
            .ok_or_else(|| to_py_err("clone destination already consumed"))?
            .publish()
            .map_err(repo_err)
    }

    fn cancel(&mut self) {
        self.pending = None;
    }
}

#[pymethods]
impl NativeRepo {
    #[staticmethod]
    fn _prepare_clone(dest: PathBuf) -> PyResult<(CloneDestination, PathBuf)> {
        let pending = talos_core::repo::HostedClone::prepare(&dest).map_err(repo_err)?;
        let root = pending.root();
        Ok((
            CloneDestination {
                pending: Some(pending),
            },
            root,
        ))
    }
}
