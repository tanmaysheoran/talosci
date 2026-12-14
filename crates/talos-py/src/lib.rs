use std::collections::BTreeMap;
use std::fs;
use std::time::Instant;

use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use talos_core::cas::{ChunkSink, FsChunkStore, Hash, InMemoryChunkStore};
use talos_core::mesh::diff::diff_mesh_layouts;
use talos_core::mesh::{
    canonicalize_stl_bytes, decode_layout, encode_file, generate_parametric_wing_stl,
    inspect_layout, MeshCodecConfig,
};
use talos_core::objects::{ActorType, ArtifactKind, Derivation, GateSummary};
use talos_core::repo::{AddOptions, TalosRepo};
use talos_lapsim::{
    builtin_track, builtin_track_names, simulate_lap, simulate_suite, AeroMap, Track, VehicleParams,
};

fn to_py_err(e: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

#[pyfunction]
fn core_version() -> &'static str {
    talos_core::core_version()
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
fn builtin_circuits() -> Vec<String> {
    builtin_track_names()
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

#[pyfunction]
fn simulate_lap_json(circuit: &str, vehicle_json: &str, aero_map_json: &str) -> PyResult<String> {
    let track = builtin_track(circuit).map_err(to_py_err)?;
    let vehicle: VehicleParams = serde_json::from_str(vehicle_json).map_err(to_py_err)?;
    let aero: AeroMap = serde_json::from_str(aero_map_json).map_err(to_py_err)?;
    let res = simulate_lap(&track, &vehicle, &aero).map_err(to_py_err)?;
    serde_json::to_string(&res).map_err(to_py_err)
}

#[pyfunction]
fn simulate_suite_json(
    circuits: Vec<String>,
    vehicle_json: &str,
    aero_map_json: &str,
) -> PyResult<String> {
    let vehicle: VehicleParams = serde_json::from_str(vehicle_json).map_err(to_py_err)?;
    let aero: AeroMap = serde_json::from_str(aero_map_json).map_err(to_py_err)?;
    let res = simulate_suite(&circuits, &vehicle, &aero).map_err(to_py_err)?;
    serde_json::to_string(&res).map_err(to_py_err)
}

#[pyfunction]
fn simulate_custom_track_json(
    track_json: &str,
    vehicle_json: &str,
    aero_map_json: &str,
) -> PyResult<String> {
    let track = Track::from_json(track_json).map_err(to_py_err)?;
    let vehicle: VehicleParams = serde_json::from_str(vehicle_json).map_err(to_py_err)?;
    let aero: AeroMap = serde_json::from_str(aero_map_json).map_err(to_py_err)?;
    let res = simulate_lap(&track, &vehicle, &aero).map_err(to_py_err)?;
    serde_json::to_string(&res).map_err(to_py_err)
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

#[pyclass(unsendable)]
struct NativeRepo {
    inner: TalosRepo,
}

#[pymethods]
impl NativeRepo {
    #[staticmethod]
    #[pyo3(signature = (root, offline=false))]
    fn init(root: &str, offline: bool) -> PyResult<Self> {
        let inner = TalosRepo::init(root, offline).map_err(to_py_err)?;
        Ok(Self { inner })
    }

    #[staticmethod]
    fn open(path: &str) -> PyResult<Self> {
        let inner = TalosRepo::open(path).map_err(to_py_err)?;
        Ok(Self { inner })
    }

    fn root(&self) -> String {
        self.inner.root().to_string_lossy().to_string()
    }

    fn status_json(&self) -> PyResult<String> {
        let rep = self.inner.status().map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    #[pyo3(signature = (paths, lazy=false, force_raw_cdc=false))]
    fn add_json(&self, paths: Vec<String>, lazy: bool, force_raw_cdc: bool) -> PyResult<String> {
        let opts = AddOptions {
            lazy,
            force_raw_cdc,
            codec_override: None,
        };
        let rep = self.inner.add(&paths, &opts).map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    fn ingest_file_json(&self, rel_path: &str) -> PyResult<String> {
        let rep = self
            .inner
            .ingest_workspace_file(rel_path)
            .map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    fn materialize_artifact(&self, artifact_id: &str, rel_path: &str) -> PyResult<()> {
        let h = Hash::from_hex(artifact_id).map_err(to_py_err)?;
        self.inner
            .materialize_artifact_to_path(&h, rel_path)
            .map_err(to_py_err)
    }

    fn get_artifact_json(&self, artifact_id: &str) -> PyResult<String> {
        let h = Hash::from_hex(artifact_id).map_err(to_py_err)?;
        let art = self.inner.get_artifact(&h).map_err(to_py_err)?;
        serde_json::to_string(&art).map_err(to_py_err)
    }

    #[pyo3(signature = (message, author=None, actor_type="human", derivations=vec![], gate_summary_json=None, tags=vec![]))]
    fn commit(
        &self,
        message: &str,
        author: Option<&str>,
        actor_type: &str,
        derivations: Vec<String>,
        gate_summary_json: Option<&str>,
        tags: Vec<String>,
    ) -> PyResult<String> {
        let at = match actor_type {
            "ci" => ActorType::Ci,
            "agent" => ActorType::Agent,
            _ => ActorType::Human,
        };
        let deriv_hashes: Vec<Hash> = derivations
            .iter()
            .map(|h| Hash::from_hex(h))
            .collect::<talos_core::Result<Vec<_>>>()
            .map_err(to_py_err)?;
        let gate_summary: Option<GateSummary> = match gate_summary_json {
            Some(j) => Some(serde_json::from_str(j).map_err(to_py_err)?),
            None => None,
        };
        let id = self
            .inner
            .commit(message, author, at, deriv_hashes, gate_summary, tags)
            .map_err(to_py_err)?;
        Ok(id.to_hex())
    }

    #[pyo3(signature = (rev=None, limit=20))]
    fn log_json(&self, rev: Option<&str>, limit: usize) -> PyResult<String> {
        let entries = self.inner.log(rev, limit).map_err(to_py_err)?;
        serde_json::to_string(&entries).map_err(to_py_err)
    }

    fn branch_list_json(&self) -> PyResult<String> {
        let list = self.inner.branch_list().map_err(to_py_err)?;
        serde_json::to_string(&list).map_err(to_py_err)
    }

    #[pyo3(signature = (name, start_rev=None))]
    fn branch_create(&self, name: &str, start_rev: Option<&str>) -> PyResult<String> {
        let id = self
            .inner
            .branch_create(name, start_rev)
            .map_err(to_py_err)?;
        Ok(id.to_hex())
    }

    fn branch_delete(&self, name: &str) -> PyResult<()> {
        self.inner.branch_delete(name).map_err(to_py_err)
    }

    #[pyo3(signature = (target_ref, lazy=false, force=false))]
    fn checkout(&self, target_ref: &str, lazy: bool, force: bool) -> PyResult<String> {
        let id = self
            .inner
            .checkout(target_ref, lazy, force)
            .map_err(to_py_err)?;
        Ok(id.to_hex())
    }

    fn hydrate_json(&self, paths: Vec<String>) -> PyResult<String> {
        let hydrated = self.inner.hydrate(&paths).map_err(to_py_err)?;
        serde_json::to_string(&hydrated).map_err(to_py_err)
    }

    #[pyo3(signature = (base_rev, head_rev, include_heatmap=false))]
    fn diff_json(&self, base_rev: &str, head_rev: &str, include_heatmap: bool) -> PyResult<String> {
        let rep = self
            .inner
            .diff(base_rev, head_rev, include_heatmap)
            .map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    #[pyo3(signature = (branch_or_rev, author=None))]
    fn merge_json(&self, branch_or_rev: &str, author: Option<&str>) -> PyResult<String> {
        let rep = self.inner.merge(branch_or_rev, author).map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    fn resolve(&self, path: &str, side: &str) -> PyResult<()> {
        self.inner.resolve(path, side).map_err(to_py_err)
    }

    #[pyo3(signature = (path, owner=None, reason=""))]
    fn lock_json(&self, path: &str, owner: Option<&str>, reason: &str) -> PyResult<String> {
        let rec = self.inner.lock(path, owner, reason).map_err(to_py_err)?;
        serde_json::to_string(&rec).map_err(to_py_err)
    }

    #[pyo3(signature = (path, force=false))]
    fn unlock(&self, path: &str, force: bool) -> PyResult<()> {
        self.inner.unlock(path, force).map_err(to_py_err)
    }

    fn record_derivation_json(&self, derivation_json: &str) -> PyResult<String> {
        let deriv: Derivation = serde_json::from_str(derivation_json).map_err(to_py_err)?;
        let id = self.inner.record_derivation(&deriv).map_err(to_py_err)?;
        Ok(id.to_hex())
    }

    fn lookup_derivation_json(&self, derivation_key: &str) -> PyResult<Option<String>> {
        let key = Hash::from_hex(derivation_key).map_err(to_py_err)?;
        match self.inner.lookup_derivation(&key).map_err(to_py_err)? {
            Some((id, deriv)) => {
                let payload = serde_json::json!({
                    "id": id.to_hex(),
                    "derivation": deriv,
                });
                Ok(Some(serde_json::to_string(&payload).map_err(to_py_err)?))
            }
            None => Ok(None),
        }
    }

    fn snapshot_derivations_json(&self, rev: &str) -> PyResult<String> {
        let list = self.inner.snapshot_derivations(rev).map_err(to_py_err)?;
        let payload: Vec<serde_json::Value> = list
            .into_iter()
            .map(|(id, d)| serde_json::json!({ "id": id.to_hex(), "derivation": d }))
            .collect();
        serde_json::to_string(&payload).map_err(to_py_err)
    }

    fn snapshot_tree_json(&self, rev: &str) -> PyResult<String> {
        let tree = self.inner.snapshot_tree(rev).map_err(to_py_err)?;
        serde_json::to_string(&tree).map_err(to_py_err)
    }

    fn get_snapshot_json(&self, rev: &str) -> PyResult<String> {
        let (id, snap) = self.inner.get_snapshot(rev).map_err(to_py_err)?;
        let payload = serde_json::json!({ "id": id.to_hex(), "snapshot": snap });
        serde_json::to_string(&payload).map_err(to_py_err)
    }

    fn read_snapshot_file<'py>(
        &self,
        py: Python<'py>,
        rev: &str,
        rel_path: &str,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let bytes = self
            .inner
            .read_snapshot_file(rev, rel_path)
            .map_err(to_py_err)?;
        Ok(PyBytes::new(py, &bytes))
    }

    #[pyo3(signature = (rev, rel_path, max_triangles=40000))]
    fn mesh_preview_at_rev_json(
        &self,
        rev: &str,
        rel_path: &str,
        max_triangles: u32,
    ) -> PyResult<String> {
        let rep = self
            .inner
            .mesh_preview_at_rev(rev, rel_path, max_triangles)
            .map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    fn list_all_derivations_json(&self) -> PyResult<String> {
        let list = self.inner.list_all_derivations().map_err(to_py_err)?;
        let payload: Vec<serde_json::Value> = list
            .into_iter()
            .map(|(id, d)| serde_json::json!({ "id": id.to_hex(), "derivation": d }))
            .collect();
        serde_json::to_string(&payload).map_err(to_py_err)
    }

    fn lineage_json(&self, target: &str) -> PyResult<String> {
        let rep = self.inner.lineage(target).map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    #[pyo3(signature = (dry_run=false))]
    fn gc_json(&self, dry_run: bool) -> PyResult<String> {
        let rep = self.inner.gc(dry_run).map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    fn mesh_inspect_json(&self, path_or_hash: &str) -> PyResult<String> {
        let rep = self.inner.mesh_inspect(path_or_hash).map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    fn mesh_verify_json(&self, path_or_hash: &str) -> PyResult<String> {
        let rep = self.inner.mesh_verify(path_or_hash).map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }

    #[pyo3(signature = (path_or_hash, max_triangles=50000))]
    fn mesh_preview_json(&self, path_or_hash: &str, max_triangles: u32) -> PyResult<String> {
        let rep = self
            .inner
            .mesh_preview(path_or_hash, max_triangles)
            .map_err(to_py_err)?;
        serde_json::to_string(&rep).map_err(to_py_err)
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(core_version, m)?)?;
    m.add_function(wrap_pyfunction!(blake3_hex, m)?)?;
    m.add_function(wrap_pyfunction!(compute_derivation_key, m)?)?;
    m.add_function(wrap_pyfunction!(builtin_circuits, m)?)?;
    m.add_function(wrap_pyfunction!(simulate_lap_json, m)?)?;
    m.add_function(wrap_pyfunction!(simulate_suite_json, m)?)?;
    m.add_function(wrap_pyfunction!(simulate_custom_track_json, m)?)?;
    m.add_function(wrap_pyfunction!(generate_wing_stl, m)?)?;
    m.add_function(wrap_pyfunction!(canonicalize_stl_file, m)?)?;
    m.add_function(wrap_pyfunction!(mesh_bench_json, m)?)?;
    m.add_class::<NativeRepo>()?;
    Ok(())
}
