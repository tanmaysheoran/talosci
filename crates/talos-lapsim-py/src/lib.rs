use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use talos_lapsim::{
    builtin_track, builtin_track_names, simulate_lap, simulate_suite, AeroMap, Track, VehicleParams,
};

fn to_py_err(error: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(error.to_string())
}

#[pyfunction]
fn builtin_circuits() -> Vec<String> {
    builtin_track_names()
        .iter()
        .map(|name| name.to_string())
        .collect()
}

#[pyfunction]
fn simulate_lap_json(
    py: Python<'_>,
    circuit: &str,
    vehicle_json: &str,
    aero_map_json: &str,
) -> PyResult<String> {
    py.allow_threads(|| {
        let track = builtin_track(circuit).map_err(to_py_err)?;
        let vehicle: VehicleParams = serde_json::from_str(vehicle_json).map_err(to_py_err)?;
        let aero: AeroMap = serde_json::from_str(aero_map_json).map_err(to_py_err)?;
        let result = simulate_lap(&track, &vehicle, &aero).map_err(to_py_err)?;
        serde_json::to_string(&result).map_err(to_py_err)
    })
}

#[pyfunction]
fn simulate_suite_json(
    py: Python<'_>,
    circuits: Vec<String>,
    vehicle_json: &str,
    aero_map_json: &str,
) -> PyResult<String> {
    py.allow_threads(|| {
        let vehicle: VehicleParams = serde_json::from_str(vehicle_json).map_err(to_py_err)?;
        let aero: AeroMap = serde_json::from_str(aero_map_json).map_err(to_py_err)?;
        let result = simulate_suite(&circuits, &vehicle, &aero).map_err(to_py_err)?;
        serde_json::to_string(&result).map_err(to_py_err)
    })
}

#[pyfunction]
fn simulate_custom_track_json(
    py: Python<'_>,
    track_json: &str,
    vehicle_json: &str,
    aero_map_json: &str,
) -> PyResult<String> {
    py.allow_threads(|| {
        let track = Track::from_json(track_json).map_err(to_py_err)?;
        let vehicle: VehicleParams = serde_json::from_str(vehicle_json).map_err(to_py_err)?;
        let aero: AeroMap = serde_json::from_str(aero_map_json).map_err(to_py_err)?;
        let result = simulate_lap(&track, &vehicle, &aero).map_err(to_py_err)?;
        serde_json::to_string(&result).map_err(to_py_err)
    })
}

#[pymodule]
fn _lapsim_native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(builtin_circuits, module)?)?;
    module.add_function(wrap_pyfunction!(simulate_lap_json, module)?)?;
    module.add_function(wrap_pyfunction!(simulate_suite_json, module)?)?;
    module.add_function(wrap_pyfunction!(simulate_custom_track_json, module)?)?;
    Ok(())
}
