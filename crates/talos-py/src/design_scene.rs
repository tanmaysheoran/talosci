use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use talos_core::design_mesh::freecad;

const MAX_JSON: usize = 16 * 1024 * 1024;

#[pyfunction]
#[pyo3(signature = (kind, bytes, *, tessellate = None))]
pub(crate) fn _design_scene(
    py: Python<'_>,
    kind: &str,
    bytes: &[u8],
    tessellate: Option<Py<PyAny>>,
) -> PyResult<String> {
    py.allow_threads(|| {
        let scene = match kind {
            "blend" => talos_core::design_mesh::blend::scene(bytes),
            "ma" => talos_core::formats::maya_scene::scene(bytes),
            "mb" => talos_core::design_mesh::maya_binary::scene(bytes),
            "cdb" => talos_core::design_mesh::cdb::scene(bytes),
            "fcstd" => match tessellate {
                Some(kernel) => freecad::scene_with_tessellator(
                    bytes,
                    Some(&mut |member| {
                        Python::with_gil(|py| {
                            kernel.call1(py, (PyBytes::new(py, member),))?.extract(py)
                        })
                        .map_err(|error| error.to_string())
                    }),
                ),
                None => freecad::scene(bytes),
            },
            "sldprt" | "sldasm" | "slddrw" => talos_core::design_mesh::solidworks::scene(bytes),
            "f3d" | "f3z" => talos_core::design_mesh::fusion::scene(bytes),
            _ => Err("Unsupported native scene format".into()),
        }?;
        let mut json = Vec::new();
        serde_json::to_writer(CappedJson(&mut json), &scene).map_err(|error| error.to_string())?;
        String::from_utf8(json).map_err(|error| error.to_string())
    })
    .map_err(PyValueError::new_err)
}

#[pyfunction]
pub(crate) fn _design_preview_png<'py>(
    py: Python<'py>,
    kind: &str,
    bytes: &[u8],
) -> PyResult<Bound<'py, PyBytes>> {
    let png = py
        .allow_threads(|| match kind {
            "sldprt" | "sldasm" | "slddrw" => {
                talos_core::design_mesh::solidworks::preview_png(bytes)
            }
            "f3d" | "f3z" => talos_core::design_mesh::fusion::preview_png(bytes),
            _ => Err("Unsupported preview format".into()),
        })
        .map_err(PyValueError::new_err)?;
    Ok(PyBytes::new(py, &png))
}

#[pyfunction]
pub(crate) fn _solidworks_assembly_refs(py: Python<'_>, bytes: &[u8]) -> PyResult<String> {
    py.allow_threads(|| {
        let refs = talos_core::design_mesh::solidworks::assembly_references(bytes)?;
        let mut json = Vec::new();
        serde_json::to_writer(CappedJson(&mut json), &refs).map_err(|error| error.to_string())?;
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
