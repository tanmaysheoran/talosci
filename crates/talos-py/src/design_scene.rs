use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

const MAX_JSON: usize = 16 * 1024 * 1024;

#[pyfunction]
pub(crate) fn _design_scene(py: Python<'_>, kind: &str, bytes: &[u8]) -> PyResult<String> {
    py.allow_threads(|| {
        let scene = match kind {
            "blend" => talos_core::design_mesh::blend::scene(bytes),
            "ma" => talos_core::formats::maya_scene::scene(bytes),
            "cdb" => talos_core::design_mesh::cdb::scene(bytes),
            _ => Err("Unsupported native scene format".into()),
        }?;
        let mut json = Vec::new();
        serde_json::to_writer(CappedJson(&mut json), &scene).map_err(|error| error.to_string())?;
        String::from_utf8(json).map_err(|error| error.to_string())
    })
    .map_err(PyValueError::new_err)
}

struct CappedJson<'a>(&'a mut Vec<u8>);

impl std::io::Write for CappedJson<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > MAX_JSON - self.0.len() {
            return Err(std::io::Error::other(
                "Native scene exceeds serialized JSON budget",
            ));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
