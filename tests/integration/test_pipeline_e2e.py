"""Phase 2 End-to-End Integration Tests (PLAN.md Phase 2 Exit Criteria):

1. Starter repo `fsae-rear-wing` runs full DAG (`geometry -> aero -> aero_map -> lap_sim`),
   produces canonical `mesh-cells-v1` STL + Apache Parquet lap traces, commits linked Derivations.
2. Editing `params/vehicle.yaml` (tire grip) yields 100% cache hit on `geometry`, `aero`,
   and `aero_map` — ONLY `lap_sim` runs and completes in < 100 ms!
3. Editing rear-wing flap AoA in `params/wing.yaml` on a branch invalidates & re-runs the full
   chain in < 5 s, evaluates `compare_to: main` regression gates, and produces full `talos lineage`
   + 3D geometric diff.
4. Violating the FSAE-2026 legality box fails the pipeline with exit code 1.
5. `f1-rear-wing` starter repo runs end-to-end across real-GPS Monza, Spa, and Monaco.
"""

from __future__ import annotations

import json
import subprocess
import sys
import time
from pathlib import Path

import pyarrow.parquet as pq
import yaml


def _run_cli(cwd: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    talos_bin = Path(sys.executable).parent / "talos"
    return subprocess.run(
        [str(talos_bin), *args],
        cwd=cwd,
        text=True,
        capture_output=True,
        check=check,
    )


def test_phase2_fsae_pipeline_cache_invalidation_gates_and_lineage(tmp_path: Path) -> None:
    # 1. Seed starter FSAE repo via CLI
    _run_cli(tmp_path, "init", "--offline", "--example", "fsae-rear-wing")
    assert (tmp_path / "talos.yaml").is_file()
    assert (tmp_path / "params" / "wing.yaml").is_file()
    assert (tmp_path / "params" / "vehicle.yaml").is_file()

    # 2. Run baseline fast profile and commit to `main`
    t0 = time.perf_counter()
    res1 = _run_cli(tmp_path, "run", "--profile", "fast", "--commit", "Baseline FSAE wing", "--json")
    t1 = time.perf_counter()
    rep1 = json.loads(res1.stdout)
    assert rep1["passed"] is True
    assert rep1["cache_misses"] == 4
    assert rep1["cache_hits"] == 0
    assert rep1["snapshot_id"] is not None
    assert (t1 - t0) < 10.0

    # Verify generated STL is watertight, canonical mesh-cells-v1, and Parquet traces exist
    geom_stage = next(s for s in rep1["stages"] if s["stage"] == "geometry")
    assert geom_stage["metrics"]["watertight"] is True
    assert geom_stage["metrics"]["legality_violations"] == 0
    assert geom_stage["metrics"]["encoding"] == "mesh-cells-v1"

    mesh_ins = json.loads(
        _run_cli(tmp_path, "mesh", "inspect", "build/rear_wing.stl", "--json").stdout
    )
    assert mesh_ins["aux_mode"] == "trivial"
    assert mesh_ins["ord_mode"] == "identity"

    traces_table = pq.read_table(tmp_path / "build" / "lap_traces.parquet")
    assert traces_table.num_rows > 500
    assert set(traces_table.column_names) >= {
        "circuit",
        "distance_m",
        "x_m",
        "y_m",
        "speed_ms",
        "ax_g",
        "ay_g",
        "downforce_n",
        "drag_n",
    }

    # 3. PHASE 2 EXIT CRITERION #1: Change tire grip in params/vehicle.yaml ->
    #    geometry, aero, and aero_map MUST be 100% CACHE HITS; only lap_sim runs in < 100 ms!
    veh_path = tmp_path / "params" / "vehicle.yaml"
    veh = yaml.safe_load(veh_path.read_text())
    veh["tires"]["mu0"] = 1.65  # +0.10 higher tire grip
    veh_path.write_text(yaml.safe_dump(veh, sort_keys=False))

    res2 = _run_cli(tmp_path, "run", "--profile", "fast", "--json")
    rep2 = json.loads(res2.stdout)
    assert rep2["passed"] is True
    assert rep2["cache_hits"] == 3, f"expected 3 cache hits, got {rep2['stages']}"
    assert rep2["cache_misses"] == 1

    by_stage2 = {s["stage"]: s for s in rep2["stages"]}
    assert by_stage2["geometry"]["cache_hit"] is True
    assert by_stage2["aero"]["cache_hit"] is True
    assert by_stage2["aero_map"]["cache_hit"] is True
    assert by_stage2["lap_sim"]["cache_hit"] is False
    assert by_stage2["lap_sim"]["wall_seconds"] < 0.10, (
        f"expected lap_sim < 100ms, got {by_stage2['lap_sim']['wall_seconds']*1000:.1f}ms"
    )
    # Higher grip must beat `main` baseline on `weighted_lap_improvement` gate!
    lap_gate = next(g for g in rep2["gates"] if g["name"] == "weighted_lap_improvement")
    assert lap_gate["status"] == "pass"

    # Restore vehicle.yaml cleanly before branching
    _run_cli(tmp_path, "checkout", "main", "--force")

    # 4. PHASE 2 EXIT CRITERION #2: Branch & increase rear-wing flap AoA in params/wing.yaml ->
    #    full 4-stage chain invalidates & re-runs in < 5 s, evaluates gates vs main, links lineage!
    _run_cli(tmp_path, "branch", "exp-flap-23")
    _run_cli(tmp_path, "checkout", "exp-flap-23")

    wing_path = tmp_path / "params" / "wing.yaml"
    wing = yaml.safe_load(wing_path.read_text())
    wing["flap"]["aoa_deg"] = 23.0
    wing_path.write_text(yaml.safe_dump(wing, sort_keys=False))

    res3 = _run_cli(
        tmp_path,
        "run",
        "--profile",
        "fast",
        "--commit",
        "Increase flap AoA to 23 deg",
        "--json",
        check=False,
    )
    rep3 = json.loads(res3.stdout)
    assert rep3["cache_hits"] == 0
    assert rep3["cache_misses"] == 4
    assert rep3["total_wall_seconds"] < 5.0, f"full rerun took {rep3['total_wall_seconds']:.2f}s"
    assert rep3["snapshot_id"] is not None

    # Verify compare_to: main gate actually evaluated (not skipped)
    lap_gate3 = next(g for g in rep3["gates"] if g["name"] == "weighted_lap_improvement")
    assert lap_gate3["status"] in ("pass", "fail")

    # Verify end-to-end Derivation lineage from build/lap_results.json all the way back to geometry!
    lin = json.loads(_run_cli(tmp_path, "lineage", "build/lap_results.json", "--json").stdout)
    upstream_stages = {n["stage"] for n in lin["upstream"]}
    assert upstream_stages == {"geometry", "aero", "aero_map", "lap_sim"}

    # Verify 3D + YAML semantic diff between main and exp-flap-23!
    diff = json.loads(_run_cli(tmp_path, "diff", "main", "exp-flap-23", "--json").stdout)
    stl_diff = next(f for f in diff["files"] if f["path"] == "build/rear_wing.stl")
    assert stl_diff["mesh_diff"]["max_dev_mm"] > 5.0
    assert stl_diff["mesh_diff"]["watertight_regression"] is False

    # 5. Legality box violation gate must fail CI with non-zero exit code!
    wing["span_mm"] = 1600.0  # exceeds fsae-2026 1400 mm span envelope
    wing_path.write_text(yaml.safe_dump(wing, sort_keys=False))
    res_bad = _run_cli(tmp_path, "run", "--profile", "fast", "--json", check=False)
    assert res_bad.returncode == 1
    rep_bad = json.loads(res_bad.stdout)
    assert rep_bad["passed"] is False
    leg_gate = next(g for g in rep_bad["gates"] if g["name"] == "legality_box_compliant")
    assert leg_gate["status"] == "fail"


def test_phase2_f1_rear_wing_starter_real_gps_circuits(tmp_path: Path) -> None:
    _run_cli(tmp_path, "init", "--offline", "--example", "f1-rear-wing")
    res = _run_cli(tmp_path, "run", "--profile", "fast", "--commit", "Baseline F1 wing", "--json")
    rep = json.loads(res.stdout)
    assert rep["passed"] is True
    lap_metrics = next(s for s in rep["stages"] if s["stage"] == "lap_sim")["metrics"]
    assert 70.0 < lap_metrics["monza_lap_time_s"] < 110.0
    assert 95.0 < lap_metrics["spa_lap_time_s"] < 140.0
    assert 65.0 < lap_metrics["monaco_lap_time_s"] < 105.0
