use pyo3::types::PyList;
use talos_core::TalosError;

use super::*;

#[pymethods]
impl NativeRepo {
    fn _stored_lengths(
        &self,
        kind: &str,
        hashes: &Bound<'_, PyList>,
    ) -> PyResult<Vec<Option<u64>>> {
        if hashes.len() > TalosRepo::STORED_LENGTH_BATCH {
            return Err(repo_err(TalosError::InvalidOperation(format!(
                "measure at most {} keys at once",
                TalosRepo::STORED_LENGTH_BATCH
            ))));
        }
        let keys = hashes
            .iter()
            .map(|item| {
                let text = item.extract::<&str>()?;
                if text.len() != 64
                    || !text
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return Err(repo_err(TalosError::InvalidHash(text.to_owned())));
                }
                Hash::from_hex(text).map_err(repo_err)
            })
            .collect::<PyResult<Vec<_>>>()?;
        self.call(|repo| repo.stored_lengths(kind, &keys))
    }
}
