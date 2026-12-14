"""Aero Map Compiler (`talos.workers.aero_map`).

Combines component aerodynamic sweeps (`aero_polar.json`) with base chassis/front-wing/undertray
aerodynamics from `params/vehicle.yaml` into a full-car 2D `(ride_height, yaw)` response surface
(`cl_grid`, `cd_grid`, `front_balance_grid`) consumed directly by Rust `talos-lapsim`.
"""

from __future__ import annotations

import json
from typing import Any

import yaml

from talos_ci.workers import WorkerContext, WorkerResult

SOLVER_NAME = "talos-aero-map"
SOLVER_VERSION = "0.1.0"
SOLVER_DIGEST = "talos-aero-map:v0.1.0:full-car-balance"


def compile_aero_map(
    polar: dict[str, Any],
    vehicle_cfg: dict[str, Any],
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Compile full-car `AeroMap` JSON matching `talos_lapsim::AeroMap` schema."""
    aero_cfg = vehicle_cfg.get("chassis_aero", {})
    ref_area = float(aero_cfg.get("reference_area_m2", 1.15))
    static_rh = float(aero_cfg.get("static_ride_height_mm", 35.0))
    min_rh = float(aero_cfg.get("min_ride_height_mm", 18.0))
    squat = float(aero_cfg.get("squat_mm_per_kn", 1.8))

    # Base car aero excluding the variable rear wing (negative CL = downforce)
    base_cl_front = float(aero_cfg.get("base_cl_front", -1.45))
    base_cl_rear = float(aero_cfg.get("base_cl_rear", -0.65))
    base_cd = float(aero_cfg.get("base_cd", 0.58))

    # Rear wing longitudinal moment contribution (usually sits behind rear axle -> slight front unloading)
    wing_rear_share = float(aero_cfg.get("rear_wing_rear_axle_share", 1.06))
    wing_area = float(polar.get("planform_area_m2", 0.45))
    area_scale = wing_area / max(ref_area, 0.1)

    ride_heights = [float(r) for r in polar.get("ride_heights_mm", [25.0, 35.0, 45.0])]
    yaw_angles = [float(y) for y in polar.get("yaw_angles_deg", [0.0, 5.0])]
    w_cl_grid = polar.get("cl_grid", [[-2.0] * len(yaw_angles)] * len(ride_heights))
    w_cd_grid = polar.get("cd_grid", [[0.6] * len(yaw_angles)] * len(ride_heights))

    cl_grid: list[list[float]] = []
    cd_grid: list[list[float]] = []
    bal_grid: list[list[float]] = []

    for i, rh in enumerate(ride_heights):
        cl_row: list[float] = []
        cd_row: list[float] = []
        bal_row: list[float] = []
        # Underbody/diffuser + front-wing ground effect sensitivity with ride height
        rh_factor = 1.0 + 0.004 * (static_rh - rh)
        rh_factor = max(0.85, min(1.20, rh_factor))
        # Lower ride height increases front downforce slightly faster (front wing proximity)
        front_rh_factor = 1.0 + 0.0055 * (static_rh - rh)
        front_rh_factor = max(0.85, min(1.25, front_rh_factor))

        for j, _yaw in enumerate(yaw_angles):
            wing_cl_ref = float(w_cl_grid[i][j]) * area_scale
            wing_cd_ref = float(w_cd_grid[i][j]) * area_scale

            cl_front = base_cl_front * front_rh_factor + wing_cl_ref * (1.0 - wing_rear_share)
            cl_rear = base_cl_rear * rh_factor + wing_cl_ref * wing_rear_share
            cl_total = cl_front + cl_rear
            cd_total = base_cd + wing_cd_ref

            df_total = max(-cl_total, 1e-6)
            front_bal_pct = ((-cl_front) / df_total) * 100.0

            cl_row.append(round(cl_total, 6))
            cd_row.append(round(cd_total, 6))
            bal_row.append(round(front_bal_pct, 4))
        cl_grid.append(cl_row)
        cd_grid.append(cd_row)
        bal_grid.append(bal_row)

    nom_i = len(ride_heights) // 2
    nom_j = 0
    for idx, y in enumerate(yaw_angles):
        if abs(y) < 1e-6:
            nom_j = idx
            break

    nom_cl = cl_grid[nom_i][nom_j]
    nom_cd = cd_grid[nom_i][nom_j]
    nom_bal = bal_grid[nom_i][nom_j]
    nom_ld = round((-nom_cl) / max(nom_cd, 1e-6), 6)

    aero_map_payload = {
        "reference_area_m2": ref_area,
        "static_ride_height_mm": static_rh,
        "min_ride_height_mm": min_rh,
        "squat_mm_per_kn": squat,
        "ride_heights_mm": ride_heights,
        "yaw_angles_deg": yaw_angles,
        "cl_grid": cl_grid,
        "cd_grid": cd_grid,
        "front_balance_grid": bal_grid,
        "cl": nom_cl,
        "cd": nom_cd,
        "front_balance_pct": nom_bal,
    }
    metrics = {
        "cl": nom_cl,
        "cd": nom_cd,
        "l_over_d": nom_ld,
        "front_balance_pct": nom_bal,
        "reference_area_m2": ref_area,
    }
    return aero_map_payload, metrics


def run_aero_map_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute the `aero_map` pipeline stage."""
    polar_path = ctx.inputs.get("polar")
    vehicle_path = ctx.inputs.get("vehicle")
    if polar_path is None:
        raise ValueError("aero_map stage requires a 'polar' input")
    polar = json.loads(polar_path.read_text())
    vehicle_cfg = yaml.safe_load(vehicle_path.read_text()) if vehicle_path is not None else {}

    aero_map_payload, metrics = compile_aero_map(polar, vehicle_cfg or {})

    map_out = ctx.outputs.get("map")
    if map_out is not None:
        map_out.parent.mkdir(parents=True, exist_ok=True)
        map_out.write_text(json.dumps(aero_map_payload, indent=2) + "\n")

    return WorkerResult(
        metrics=metrics,
        solver_name=SOLVER_NAME,
        solver_version=SOLVER_VERSION,
        solver_digest=SOLVER_DIGEST,
        mesh_cells=0,
        atr_units=0.002,
    )
