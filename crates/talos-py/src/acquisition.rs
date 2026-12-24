use std::sync::TryLockError;

use pyo3::types::{PyBool, PyList, PyTuple};
use talos_core::repo::{
    Acquisition, AcquisitionLimits, AcquisitionRequest, AcquisitionSpec, BlobKey, BlobKind,
};
use talos_core::TalosError;

use super::*;

#[pyclass(frozen, module = "talos_ci._native")]
pub(super) struct NativeAcquisition {
    owner: Py<NativeRepo>,
    state: Mutex<Option<Acquisition>>,
}

type RequestRow = (&'static str, String);

fn invalid(message: impl Into<String>) -> TalosError {
    TalosError::InvalidOperation(message.into())
}

fn parse_key(kind: &str, hash: &str) -> talos_core::Result<BlobKey> {
    let kind =
        BlobKind::from_name(kind).ok_or_else(|| invalid(format!("unknown blob kind '{kind}'")))?;
    let canonical = hash
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if hash.len() != 64 || !canonical {
        return Err(TalosError::InvalidHash(hash.to_owned()));
    }
    let hash = Hash::from_hex(hash)?;
    Ok(BlobKey { kind, hash })
}

fn drive<T: Send>(
    repo: &Bound<'_, NativeRepo>,
    handle: &Bound<'_, NativeAcquisition>,
    operation: impl FnOnce(&mut Option<Acquisition>, &TalosRepo) -> talos_core::Result<T> + Send,
) -> PyResult<T> {
    let handle = handle.get();
    if handle.owner.as_ptr() != repo.as_ptr() {
        return Err(repo_err(invalid(
            "acquisition belongs to another repository instance",
        )));
    }
    let native = repo.borrow();
    let inner = &native.inner;
    let state = &handle.state;
    repo.py()
        .allow_threads(move || {
            let mut state = state.try_lock().map_err(|error| match error {
                TryLockError::WouldBlock => invalid("acquisition is already in use"),
                TryLockError::Poisoned(_) => invalid("acquisition is closed"),
            })?;
            if state.is_none() {
                return Err(invalid("acquisition is closed"));
            }
            let repo = inner
                .lock()
                .map_err(|_| invalid("repository lock poisoned"))?;
            let result = operation(&mut state, &repo);
            if result.is_err() {
                *state = None;
            }
            result
        })
        .map_err(repo_err)
}

fn advance<T: Send>(
    repo: &Bound<'_, NativeRepo>,
    handle: &Bound<'_, NativeAcquisition>,
    operation: impl FnOnce(&mut Acquisition, &TalosRepo) -> talos_core::Result<T> + Send,
) -> PyResult<T> {
    drive(repo, handle, |state, repo| match state {
        Some(acquisition) => operation(acquisition, repo),
        None => Err(invalid("acquisition is closed")),
    })
}

#[pymethods]
impl NativeRepo {
    fn _start_acquisition(slf: &Bound<'_, Self>, spec_json: &str) -> PyResult<NativeAcquisition> {
        let spec: AcquisitionSpec = serde_json::from_str(spec_json).map_err(to_py_err)?;
        let native = slf.borrow();
        let inner = &native.inner;
        let acquisition = slf
            .py()
            .allow_threads(move || {
                let repo = inner
                    .lock()
                    .map_err(|_| invalid("repository lock poisoned"))?;
                repo.start_acquisition(spec)
            })
            .map_err(repo_err)?;
        Ok(NativeAcquisition {
            owner: slf.clone().unbind(),
            state: Mutex::new(Some(acquisition)),
        })
    }

    fn _next_requests(
        slf: &Bound<'_, Self>,
        handle: &Bound<'_, NativeAcquisition>,
    ) -> PyResult<(&'static str, Vec<RequestRow>)> {
        let request = advance(slf, handle, |state, repo| state.next_requests(repo))?;
        let (operation, keys) = match request {
            AcquisitionRequest::Probe(keys) => ("probe", keys),
            AcquisitionRequest::Read(keys) => ("read", keys),
            AcquisitionRequest::Ready => ("ready", Vec::new()),
        };
        let rows = keys
            .into_iter()
            .map(|key| (key.kind.as_str(), key.hash.to_hex()))
            .collect();
        Ok((operation, rows))
    }

    fn _accept_probe(
        slf: &Bound<'_, Self>,
        handle: &Bound<'_, NativeAcquisition>,
        present: &Bound<'_, PyList>,
    ) -> PyResult<()> {
        if present.len() > AcquisitionLimits::default().max_probe_keys {
            return Err(repo_err(invalid("too many probe answers")));
        }
        let answers = present
            .iter()
            .map(|item| Ok(item.downcast::<PyBool>()?.is_true()))
            .collect::<PyResult<Vec<_>>>()?;
        advance(slf, handle, |state, repo| {
            state.accept_probe(repo, &answers)
        })
    }

    fn _accept_page(
        slf: &Bound<'_, Self>,
        handle: &Bound<'_, NativeAcquisition>,
        records: &Bound<'_, PyList>,
    ) -> PyResult<()> {
        if records.len() > AcquisitionLimits::default().max_records {
            return Err(repo_err(invalid("too many page records")));
        }
        let mut keys = Vec::with_capacity(records.len());
        let mut payloads = Vec::with_capacity(records.len());
        for item in records.iter() {
            let (kind, hash, payload): (String, String, Bound<'_, PyAny>) =
                item.downcast::<PyTuple>()?.extract()?;
            keys.push(parse_key(&kind, &hash).map_err(repo_err)?);
            payloads.push(payload.downcast::<PyBytes>()?.clone());
        }
        let page: Vec<(BlobKey, &[u8])> = keys
            .into_iter()
            .zip(payloads.iter().map(|payload| payload.as_bytes()))
            .collect();
        advance(slf, handle, |state, repo| state.accept_page(repo, &page))
    }

    fn _finish_acquisition(
        slf: &Bound<'_, Self>,
        handle: &Bound<'_, NativeAcquisition>,
    ) -> PyResult<String> {
        let report = drive(slf, handle, |state, repo| match state.take() {
            Some(acquisition) => acquisition.finish(repo),
            None => Err(invalid("acquisition is closed")),
        })?;
        json(&report)
    }

    fn _cancel_acquisition(
        slf: &Bound<'_, Self>,
        handle: &Bound<'_, NativeAcquisition>,
    ) -> PyResult<bool> {
        let handle = handle.get();
        if handle.owner.as_ptr() != slf.as_ptr() {
            return Err(repo_err(invalid(
                "acquisition belongs to another repository instance",
            )));
        }
        let state = &handle.state;
        Ok(slf.py().allow_threads(move || {
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            state.take().is_some()
        }))
    }
}
