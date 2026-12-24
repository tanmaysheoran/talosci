use pyo3::types::{PyList, PyTuple};
use talos_core::TalosError;

use super::*;

type InstalledPage = (Vec<bool>, Option<usize>, bool);

fn parse_key(text: &str) -> talos_core::Result<Hash> {
    let hash = Hash::from_hex(text)?;
    if hash.to_hex() != text {
        return Err(TalosError::InvalidHash(text.to_owned()));
    }
    Ok(hash)
}

#[pymethods]
impl NativeRepo {
    fn _install_chunk_page(
        &self,
        py: Python<'_>,
        records: &Bound<'_, PyList>,
    ) -> PyResult<InstalledPage> {
        if records.len() > TalosRepo::INSTALL_PAGE_KEYS {
            return Err(repo_err(TalosError::InvalidOperation(format!(
                "install between 1 and {} chunks at once",
                TalosRepo::INSTALL_PAGE_KEYS
            ))));
        }
        let mut hashes = Vec::with_capacity(records.len());
        let mut payloads = Vec::with_capacity(records.len());
        for item in records.iter() {
            let (key, payload): (Bound<'_, PyAny>, Bound<'_, PyAny>) =
                item.downcast::<PyTuple>()?.extract()?;
            hashes.push(parse_key(key.extract::<&str>()?).map_err(repo_err)?);
            payloads.push(payload.downcast::<PyBytes>()?.clone());
        }
        let page: Vec<(Hash, &[u8])> = hashes
            .into_iter()
            .zip(payloads.iter().map(|payload| payload.as_bytes()))
            .collect();
        let inner = &self.inner;
        let outcome = py
            .allow_threads(|| {
                let repo = inner
                    .lock()
                    .map_err(|_| TalosError::InvalidOperation("repository lock poisoned".into()))?;
                repo.install_chunk_page(&page)
            })
            .map_err(repo_err)?;
        Ok(match outcome {
            Ok(stored) => (stored, None, false),
            Err(rejection) => (Vec::new(), Some(rejection.index), rejection.conflict),
        })
    }
}
