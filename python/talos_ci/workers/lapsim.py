"""Rust QSS Lap-Time Simulator worker (`talos.workers.lapsim_rust`).

Bridges `aero_map.json` + `params/vehicle.yaml` into pure Rust `talos-lapsim` via PyO3,
writes structured `lap_results.json`, and serializes full distance-aligned traces into
Apache Parquet (`lap_traces.parquet`).
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pyarrow as pa
import pyarrow.parquet as pq
import yaml

from talos_ci.track_tools import load_track_spec
from talos_ci.vcs import builtin_circuits, simulate_custom_track, simulate_suite
from talos_ci.workers import WorkerContext, WorkerResult

# Warm PyArrow's internal C++ type registry once on module load so stage execution
# timings reflect actual Rust lap-sim + Parquet I/O rather than one-time library init.
_PA_WARM = pa.array([], type=pa.float64())

SOLVER_NAME = "talos-lapsim-rust"
SOLVER_VERSION = "0.1.0"
SOLVER_DIGEST = "talos-lapsim-rust:v0.1.0:qss-ggv-rk2"

# Default multi-circuit weighting (normalized automatically over the active circuit list)
DEFAULT_CIRCUIT_WEIGHTS: dict[str, float] = {
    "fsae_skidpad": 1.0,
    "fsae_accel": 1.0,
    "fsae_accel_75m": 1.0,
    "fsae_autocross": 2.0,
    "fsae_endurance": 2.0,
    "monza": 1.0,
    "spa": 1.0,
    "monaco": 1.0,
}


def vehicle_yaml_to_lapsim_params(vehicle_cfg: dict[str, Any]) -> dict[str, Any]:
    """Map nested `params/vehicle.yaml` cleanly into `talos_lapsim::VehicleParams` JSON."""
    v = vehicle_cfg.get("vehicle", vehicle_cfg)
    tires = vehicle_cfg.get("tires", {})
    pt = vehicle_cfg.get("powertrain", {})
    brakes = vehicle_cfg.get("brakes", {})

    return {
        "mass_kg": float(v.get("mass_kg", 265.0)),
        "g_ms2": float(v.get("g_ms2", 9.80665)),
        "air_density_kg_m3": float(v.get("air_density_kg_m3", 1.225)),
        "tire_mu0": float(tires.get("mu0", v.get("tire_mu0", 1.55))),
        "tire_load_sensitivity": float(
            tires.get("load_sensitivity", v.get("tire_load_sensitivity", 0.00018))
        ),
        "tire_fz0_n": float(tires.get("fz0_n", v.get("tire_fz0_n", 650.0))),
        "tire_mu_min": float(tires.get("mu_min", v.get("tire_mu_min", 0.8))),
        "tire_long_scale": float(tires.get("long_scale", v.get("tire_long_scale", 1.0))),
        "target_front_balance_pct": float(v.get("target_front_balance_pct", 45.0)),
        "balance_penalty_per_pct": float(v.get("balance_penalty_per_pct", 0.008)),
        "power_kw": float(pt.get("power_kw", v.get("power_kw", 80.0))),
        "drivetrain_eff": float(pt.get("drivetrain_eff", v.get("drivetrain_eff", 0.92))),
        "max_wheel_force_n": float(pt.get("max_wheel_force_n", v.get("max_wheel_force_n", 4200.0))),
        "v_max_gear_ms": float(pt.get("v_max_gear_ms", v.get("v_max_gear_ms", 36.0))),
        "rolling_resistance_crr": float(v.get("rolling_resistance_crr", 0.015)),
        "max_brake_g": float(brakes.get("max_brake_g", v.get("max_brake_g", 2.8))),
        "driven_weight_fraction": float(
            pt.get("driven_weight_fraction", v.get("driven_weight_fraction", 0.65))
        ),
    }


def write_traces_parquet(results: list[dict[str, Any]], out_path: Path) -> None:
    """Serialize all simulated circuit traces to a compressed Apache Parquet table."""
    circuits: list[str] = []
    distance_m: list[float] = []
    x_m: list[float] = []
    y_m: list[float] = []
    speed_ms: list[float] = []
    ax_g: list[float] = []
    ay_g: list[float] = []
    downforce_n: list[float] = []
    drag_n: list[float] = []
    throttle: list[float] = []
    brake: list[float] = []

    for r in results:
        cname = r["circuit"]
        for pt in r["trace"]:
            circuits.append(cname)
            distance_m.append(float(pt["distance_m"]))
            x_m.append(float(pt["x_m"]))
            y_m.append(float(pt["y_m"]))
            speed_ms.append(float(pt["speed_ms"]))
            ax_g.append(float(pt["ax_g"]))
            ay_g.append(float(pt["ay_g"]))
            downforce_n.append(float(pt["downforce_n"]))
            drag_n.append(float(pt["drag_n"]))
            throttle.append(float(pt["throttle"]))
            brake.append(float(pt["brake"]))

    table = pa.table(
        {
            "circuit": pa.array(circuits, type=pa.string()),
            "distance_m": pa.array(distance_m, type=pa.float64()),
            "x_m": pa.array(x_m, type=pa.float64()),
            "y_m": pa.array(y_m, type=pa.float64()),
            "speed_ms": pa.array(speed_ms, type=pa.float64()),
            "ax_g": pa.array(ax_g, type=pa.float64()),
            "ay_g": pa.array(ay_g, type=pa.float64()),
            "downforce_n": pa.array(downforce_n, type=pa.float64()),
            "drag_n": pa.array(drag_n, type=pa.float64()),
            "throttle": pa.array(throttle, type=pa.float64()),
            "brake": pa.array(brake, type=pa.float64()),
        }
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    pq.write_table(table, out_path, compression="zstd")


def run_lapsim_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute the `lap_sim` stage using Rust `talos-lapsim`."""
    aero_map_path = ctx.inputs.get("aero_map")
    vehicle_path = ctx.inputs.get("vehicle")
    if aero_map_path is None or vehicle_path is None:
        raise ValueError("lap_sim stage requires 'aero_map' and 'vehicle' inputs")

    aero_map = json.loads(aero_map_path.read_text())
    vehicle_cfg = yaml.safe_load(vehicle_path.read_text()) or {}
    vehicle_params = vehicle_yaml_to_lapsim_params(vehicle_cfg)

    circuits = [
        str(c)
        for c in ctx.params.get(
            "circuits", ["fsae_skidpad", "fsae_accel", "fsae_autocross"]
        )
    ]
    custom_weights = ctx.params.get("circuit_weights", {})

    builtin_set = set(builtin_circuits())
    builtin_to_run: list[str] = []
    custom_specs: list[dict[str, Any]] = []

    for entry in circuits:
        if entry in builtin_set:
            builtin_to_run.append(entry)
        else:
            candidate = (ctx.repo_root / entry).resolve()
            if not candidate.is_relative_to(ctx.repo_root.resolve()) or not candidate.is_file():
                raise ValueError(f"Unknown built-in circuit or missing track file: '{entry}'")
            custom_specs.append(load_track_spec(candidate.read_bytes(), candidate.name))

    track_input = ctx.inputs.get("track")
    if track_input is not None and track_input.is_file():
        custom_specs.append(load_track_spec(track_input.read_bytes(), track_input.name))

    suite_results: list[dict[str, Any]] = []
    if builtin_to_run:
        suite_results.extend(simulate_suite(builtin_to_run, vehicle_params, aero_map))
    for spec in custom_specs:
        suite_results.append(simulate_custom_track(spec, vehicle_params, aero_map))

    weighted_num = 0.0
    weighted_den = 0.0
    per_circuit_summary: dict[str, dict[str, Any]] = {}
    metrics: dict[str, Any] = {}

    for r in suite_results:
        cname = r["circuit"]
        lap_t = round(float(r["lap_time_s"]), 4)
        w = float(custom_weights.get(cname, DEFAULT_CIRCUIT_WEIGHTS.get(cname, 1.0)))
        weighted_num += w * lap_t
        weighted_den += w

        per_circuit_summary[cname] = {
            "category": r["category"],
            "track_length_m": round(float(r["track_length_m"]), 2),
            "lap_time_s": lap_t,
            "sector_times_s": [round(float(s), 4) for s in r["sector_times_s"]],
            "top_speed_ms": round(float(r["top_speed_ms"]), 3),
            "top_speed_kmh": round(float(r["top_speed_ms"]) * 3.6, 2),
            "min_speed_ms": round(float(r["min_speed_ms"]), 3),
            "avg_speed_ms": round(float(r["avg_speed_ms"]), 3),
            "max_lat_g": round(float(r["max_lat_g"]), 3),
            "max_accel_g": round(float(r["max_accel_g"]), 3),
            "max_brake_g": round(float(r["max_brake_g"]), 3),
        }
        metrics[f"{cname}_lap_time_s"] = lap_t
        metrics[f"{cname}_top_speed_kmh"] = round(float(r["top_speed_ms"]) * 3.6, 2)

    weighted_lap_time = round(weighted_num / max(weighted_den, 1e-9), 4)
    metrics["weighted_lap_time_s"] = weighted_lap_time
    metrics["circuits_count"] = len(suite_results)

    results_out = ctx.outputs.get("results")
    if results_out is not None:
        results_out.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "weighted_lap_time_s": weighted_lap_time,
            "vehicle": vehicle_params,
            "circuits": per_circuit_summary,
        }
        results_out.write_text(json.dumps(payload, indent=2) + "\n")

    traces_out = ctx.outputs.get("traces")
    if traces_out is not None:
        write_traces_parquet(suite_results, traces_out)

    return WorkerResult(
        metrics=metrics,
        solver_name=SOLVER_NAME,
        solver_version=SOLVER_VERSION,
        solver_digest=SOLVER_DIGEST,
        mesh_cells=0,
        atr_units=0.005,
    )
