use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use talos_core::cas::{ChunkSink, FsChunkStore, Hash, InMemoryChunkStore};
use talos_core::mesh::diff::diff_mesh_layouts;
use talos_core::mesh::{
    canonicalize_stl_bytes, decode_layout, encode_file, generate_parametric_wing_stl,
    inspect_layout, MeshCodecConfig,
};
use talos_core::objects::{ActorType, ArtifactKind, Derivation, GateSummary};
use talos_core::repo::config::GlobalConfig;
use talos_core::repo::{AddOptions, TalosRepo};

pyo3::create_exception!(
    talos_ci._native,
    StorageDurabilityError,
    PyRuntimeError,
    "Talos could not store or confirm data durably."
);

fn to_py_err(e: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

fn repo_err(error: talos_core::TalosError) -> PyErr {
    let Some(context) = error.storage_failure() else {
        return to_py_err(error);
    };
    let raised = StorageDurabilityError::new_err(error.to_string());
    Python::with_gil(|py| {
        let value = raised.value(py);
        value.setattr("phase", context.phase().as_str())?;
        value.setattr("path", context.path().to_string_lossy())?;
        value.setattr("os_code", context.os_code())?;
        value.setattr("installed", context.installed())?;
        value.setattr("recorded", context.recorded())
    })
    .map_or_else(|failure| failure, |()| raised)
}

#[pyfunction]
fn core_version() -> &'static str {
    talos_core::core_version()
}

#[pyfunction]
fn cuda_build() -> PyResult<String> {
    Ok(talos_core::cuda::build()
        .map_err(to_py_err)?
        .display()
        .to_string())
}

#[pyfunction]
fn cuda_cache_path() -> String {
    talos_core::cuda::cache_path().display().to_string()
}

#[pyfunction]
fn gpu_usage() -> (u64, u64, u64, u64) {
    talos_core::gpu::usage()
}

#[pyfunction]
fn cuda_usage() -> (u64, u64, u64) {
    talos_core::cuda::usage()
}

#[pyfunction]
fn replace_file_durably(path: &str, data: &[u8], boundary: &str) -> PyResult<()> {
    talos_core::cas::replace_owned_file(Path::new(path), data, Path::new(boundary))
        .map_err(repo_err)
}

#[pyfunction]
fn blake3_hex(data: &[u8]) -> String {
    talos_core::blake3_hex(data)
}

#[pyfunction]
fn compute_derivation_key(
    stage: &str,
    inputs_json: &str,
    params_json: &str,
    solver_digest: &str,
) -> PyResult<String> {
    let raw_inputs: BTreeMap<String, String> =
        serde_json::from_str(inputs_json).map_err(to_py_err)?;
    let mut inputs = BTreeMap::new();
    for (k, v) in raw_inputs {
        inputs.insert(k, Hash::from_hex(&v).map_err(to_py_err)?);
    }
    let params: serde_json::Value = serde_json::from_str(params_json).map_err(to_py_err)?;
    Ok(Derivation::compute_key(stage, &inputs, &params, solver_digest).to_hex())
}

#[pyfunction]
#[pyo3(signature = (span_mm=1200.0, chord_mm=350.0, flap_aoa_deg=12.0, span_segs=60, chord_segs=24, canonical=true))]
fn generate_wing_stl<'py>(
    py: Python<'py>,
    span_mm: f32,
    chord_mm: f32,
    flap_aoa_deg: f32,
    span_segs: usize,
    chord_segs: usize,
    canonical: bool,
) -> Bound<'py, PyBytes> {
    let bytes = generate_parametric_wing_stl(
        span_mm,
        chord_mm,
        flap_aoa_deg,
        span_segs,
        chord_segs,
        canonical,
    );
    PyBytes::new(py, &bytes)
}

#[pyfunction]
fn canonicalize_stl_file(in_path: &str, out_path: &str) -> PyResult<String> {
    let input = fs::read(in_path).map_err(to_py_err)?;
    let canon = canonicalize_stl_bytes(&input).map_err(to_py_err)?;
    fs::write(out_path, &canon).map_err(to_py_err)?;
    let summary = serde_json::json!({
        "input_path": in_path,
        "output_path": out_path,
        "input_bytes": input.len(),
        "output_bytes": canon.len(),
        "content_hash": Hash::of_bytes(&canon).to_hex(),
    });
    serde_json::to_string(&summary).map_err(to_py_err)
}

/// Live benchmark comparing `mesh-cells-v1` vs `raw-cdc` on disk (Zstd-3) for MESH_CODEC_PLAN.md §12.
#[pyfunction]
#[pyo3(signature = (input_path=None))]
fn mesh_bench_json(input_path: Option<&str>) -> PyResult<String> {
    let raw_bytes = match input_path {
        Some(p) => fs::read(p).map_err(to_py_err)?,
        None => generate_parametric_wing_stl(1200.0, 350.0, 12.0, 200, 40, false),
    };
    let n_bytes = raw_bytes.len() as f64;

    let dir_mesh = tempfile::tempdir().map_err(to_py_err)?;
    let store_mesh = FsChunkStore::new(dir_mesh.path().join("chunks")).map_err(to_py_err)?;
    let cfg = MeshCodecConfig::default();

    let t0 = Instant::now();
    let out_mesh = encode_file(
        "bench.stl",
        ArtifactKind::CadStl,
        &raw_bytes,
        &cfg,
        &store_mesh,
    )
    .map_err(to_py_err)?;
    let enc_mesh_s = t0.elapsed().as_secs_f64().max(1e-9);

    let t1 = Instant::now();
    let dec_mesh = decode_layout(&out_mesh.layout, &store_mesh).map_err(to_py_err)?;
    let dec_mesh_s = t1.elapsed().as_secs_f64().max(1e-9);
    if dec_mesh != raw_bytes {
        return Err(PyRuntimeError::new_err(
            "mesh-cells-v1 bench roundtrip mismatch",
        ));
    }

    let mesh_disk_bytes: u64 = out_mesh
        .layout
        .referenced_chunks()
        .iter()
        .map(|h| store_mesh.disk_size(h).unwrap_or(0))
        .sum();

    let dir_raw = tempfile::tempdir().map_err(to_py_err)?;
    let store_raw = FsChunkStore::new(dir_raw.path().join("chunks")).map_err(to_py_err)?;
    let t2 = Instant::now();
    let raw_chunks = store_raw.put_stream(&raw_bytes).map_err(to_py_err)?;
    let enc_raw_s = t2.elapsed().as_secs_f64().max(1e-9);

    let raw_disk_bytes: u64 = raw_chunks
        .iter()
        .map(|c| store_raw.disk_size(&c.hash).unwrap_or(0))
        .sum();

    let inspect = inspect_layout(
        &out_mesh.layout,
        out_mesh.fallback_reason.map(|r| r.as_str().to_string()),
    );
    let tris = inspect.triangle_count.unwrap_or(1).max(1) as f64;

    let flap_reuse_ratio = if input_path.is_none() {
        let raw_b = generate_parametric_wing_stl(1200.0, 350.0, 15.0, 200, 40, false);
        let mem = InMemoryChunkStore::new();
        let oa = encode_file("wing.stl", ArtifactKind::CadStl, &raw_bytes, &cfg, &mem)
            .map_err(to_py_err)?;
        let ob =
            encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &mem).map_err(to_py_err)?;
        let d = diff_mesh_layouts(&oa.layout, &ob.layout, &mem).map_err(to_py_err)?;
        Some(d.cell_reuse_ratio)
    } else {
        None
    };

    let report = serde_json::json!({
        "raw_bytes": raw_bytes.len(),
        "triangle_count": inspect.triangle_count,
        "encoding": inspect.encoding,
        "cell_count": inspect.cell_count,
        "mesh_disk_bytes": mesh_disk_bytes,
        "raw_cdc_disk_bytes": raw_disk_bytes,
        "mesh_disk_bytes_per_tri": (mesh_disk_bytes as f64) / tris,
        "raw_cdc_disk_bytes_per_tri": (raw_disk_bytes as f64) / tris,
        "compression_ratio_vs_raw_file": (raw_bytes.len() as f64) / (mesh_disk_bytes.max(1) as f64),
        "savings_vs_raw_cdc_pct": ((raw_disk_bytes as f64 - mesh_disk_bytes as f64) / (raw_disk_bytes.max(1) as f64)) * 100.0,
        "encode_mesh_mb_s": (n_bytes / 1_048_576.0) / enc_mesh_s,
        "decode_mesh_mb_s": (n_bytes / 1_048_576.0) / dec_mesh_s,
        "encode_raw_cdc_mb_s": (n_bytes / 1_048_576.0) / enc_raw_s,
        "stream_breakdown": {
            "head_bytes": inspect.head_bytes,
            "geom_bytes": inspect.geom_bytes,
            "aux_mode": inspect.aux_mode,
            "aux_bytes": inspect.aux_bytes,
            "ord_mode": inspect.ord_mode,
            "ord_bytes": inspect.ord_bytes,
        },
        "flap_edit_cell_reuse_ratio": flap_reuse_ratio,
    });
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyclass]
struct NativeRepo {
    inner: Mutex<TalosRepo>,
}

impl NativeRepo {
    fn guard(&self) -> PyResult<MutexGuard<'_, TalosRepo>> {
        self.inner
            .lock()
            .map_err(|_| PyRuntimeError::new_err("repository lock poisoned"))
    }

    fn call<T>(&self, f: impl FnOnce(&mut TalosRepo) -> talos_core::Result<T>) -> PyResult<T> {
        let mut repo = self.guard()?;
        f(&mut repo).map_err(repo_err)
    }

    fn call_json<T: serde::Serialize>(
        &self,
        f: impl FnOnce(&mut TalosRepo) -> talos_core::Result<T>,
    ) -> PyResult<String> {
        json(&self.call(f)?)
    }

    fn call_hex(
        &self,
        f: impl FnOnce(&mut TalosRepo) -> talos_core::Result<Hash>,
    ) -> PyResult<String> {
        Ok(self.call(f)?.to_hex())
    }
}

mod acquisition;
mod blob_sizes;
mod design_scene;
mod history;
mod installation;
mod interchange;
mod mesh_merge;
mod mesh_preview;
mod outgoing;
mod publication;
mod recovery;
mod storage;
mod sync;
mod transport;
mod unchanged;
mod workspace;
mod workspace_history;

fn parse_hash(s: &str) -> PyResult<Hash> {
    Hash::from_hex(s).map_err(to_py_err)
}

fn json(value: &impl serde::Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(to_py_err)
}
#[pyfunction]
fn global_config_get(key: &str) -> PyResult<Option<String>> {
    let g = GlobalConfig::load().map_err(to_py_err)?;
    g.get_key(key).map_err(to_py_err)
}

/// Resolve a history cutoff to its RFC 3339 UTC instant.
#[pyfunction]
fn parse_cutoff(value: &str) -> PyResult<String> {
    talos_core::repo::parse_cutoff(value)
        .map(|time| time.to_rfc3339())
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

#[pyfunction]
fn global_config_set(key: &str, value: &str) -> PyResult<()> {
    let mut g = GlobalConfig::load().map_err(to_py_err)?;
    g.set_key(key, value).map_err(to_py_err)?;
    g.save().map_err(repo_err)
}

#[pyfunction]
fn global_config_unset(key: &str) -> PyResult<bool> {
    let mut g = GlobalConfig::load().map_err(to_py_err)?;
    let removed = g.unset_key(key).map_err(to_py_err)?;
    g.save().map_err(repo_err)?;
    Ok(removed)
}

#[pyfunction]
fn global_config_list_json() -> PyResult<String> {
    let g = GlobalConfig::load().map_err(to_py_err)?;
    let mut out = BTreeMap::new();
    for key in [
        "compute.gpu",
        "compute.backend",
        "history.record_offset",
        "user.name",
        "user.email",
        "core.editor",
    ] {
        if let Some(value) = g.get_key(key).map_err(to_py_err)? {
            out.insert(key.to_string(), value);
        }
    }
    serde_json::to_string(&out).map_err(to_py_err)
}

#[pyfunction]
fn global_effective_author() -> PyResult<String> {
    let g = GlobalConfig::load().map_err(to_py_err)?;
    let env_author = std::env::var("TALOS_AUTHOR").ok();
    let env_user = std::env::var("USER").ok();
    Ok(g.effective_author(env_author.as_deref(), env_user.as_deref()))
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(core_version, m)?)?;
    m.add_function(wrap_pyfunction!(cuda_build, m)?)?;
    m.add_function(wrap_pyfunction!(cuda_cache_path, m)?)?;
    m.add_function(wrap_pyfunction!(cuda_usage, m)?)?;
    m.add_function(wrap_pyfunction!(gpu_usage, m)?)?;
    m.add_function(wrap_pyfunction!(blake3_hex, m)?)?;
    m.add_function(wrap_pyfunction!(replace_file_durably, m)?)?;
    m.add_function(wrap_pyfunction!(compute_derivation_key, m)?)?;
    m.add_function(wrap_pyfunction!(generate_wing_stl, m)?)?;
    m.add_function(wrap_pyfunction!(canonicalize_stl_file, m)?)?;
    m.add_function(wrap_pyfunction!(mesh_bench_json, m)?)?;
    m.add_function(wrap_pyfunction!(global_config_get, m)?)?;
    m.add_function(wrap_pyfunction!(global_config_set, m)?)?;
    m.add_function(wrap_pyfunction!(parse_cutoff, m)?)?;
    m.add_function(wrap_pyfunction!(global_config_unset, m)?)?;
    m.add_function(wrap_pyfunction!(global_config_list_json, m)?)?;
    m.add_function(wrap_pyfunction!(global_effective_author, m)?)?;
    m.add_function(wrap_pyfunction!(mesh_preview::preview_stl, m)?)?;
    m.add_function(wrap_pyfunction!(design_scene::_design_scene, m)?)?;
    m.add_function(wrap_pyfunction!(design_scene::_design_preview_png, m)?)?;
    m.add_function(wrap_pyfunction!(
        design_scene::_solidworks_assembly_refs,
        m
    )?)?;
    m.add_class::<mesh_preview::MeshPreview>()?;
    m.add(
        "PreviewLimitError",
        m.py().get_type::<mesh_preview::PreviewLimitError>(),
    )?;
    m.add_class::<NativeRepo>()?;
    m.add(
        "StorageDurabilityError",
        m.py().get_type::<StorageDurabilityError>(),
    )?;
    m.add(
        "PublicationAuditError",
        m.py().get_type::<publication::PublicationAuditError>(),
    )?;
    m.add(
        "PublicationLockError",
        m.py().get_type::<publication::PublicationLockError>(),
    )?;
    m.add_function(wrap_pyfunction!(interchange::serve_ssh, m)?)?;
    Ok(())
}
mod changes;
