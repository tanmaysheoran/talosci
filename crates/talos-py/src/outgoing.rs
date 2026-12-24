use super::*;

#[pymethods]
impl NativeRepo {
    #[staticmethod]
    #[pyo3(signature = (content_hash, payload, size=None))]
    fn _inspect_outgoing_layout(
        py: Python<'_>,
        content_hash: &str,
        payload: &Bound<'_, PyBytes>,
        size: Option<u64>,
    ) -> PyResult<(u64, Vec<String>)> {
        let content = parse_hash(content_hash)?;
        let raw = payload.as_bytes();
        let (size, chunks) = py
            .allow_threads(|| TalosRepo::inspect_outgoing_layout(&content, raw, size))
            .map_err(repo_err)?;
        Ok((size, chunks.iter().map(Hash::to_hex).collect()))
    }
}
