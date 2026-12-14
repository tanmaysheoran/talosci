"""Fast-fidelity aerodynamics worker (`neuralfoil_vlm`): NeuralFoil XFoil neural-net surrogate
+ 3D finite-wing Prandtl lifting-line correction (with Hoerner endplate effective-AR boost)
+ Smith multi-element slot interaction + ground-effect ride-height scaling & yaw sensitivity.
"""

from __future__ import annotations

import json
import math
import os
from typing import Any

import numpy as np
import yaml

from talos_ci.workers import WorkerContext, WorkerResult
from talos_ci.workers.geometry import naca4_section_xy

# Prevent matplotlib non-writable config warnings inside sandboxed/containerized environments.
os.environ.setdefault("MPLCONFIGDIR", "/tmp/talos_mpl_cache")

SOLVER_NAME = "neuralfoil_vlm"
SOLVER_VERSION = "0.3.3"
SOLVER_DIGEST = "neuralfoil_vlm:v0.3.3:prandtl-hoerner-slot-ge-v1"

AIR_DENSITY_KG_M3 = 1.225
KINEMATIC_VISCOSITY_M2_S = 1.48e-5


def _naca4_neuralfoil_coords(code: str, n_per_side: int = 80) -> np.ndarray:
    """Return standard TE->upper->LE->lower->TE NACA 4-digit coordinates for NeuralFoil."""
    digits = "".join(ch for ch in str(code) if ch.isdigit())
    if len(digits) != 4:
        digits = "4415"
    m = int(digits[0]) / 100.0
    p = int(digits[1]) / 10.0
    t = int(digits[2:]) / 100.0

    beta = np.linspace(0.0, math.pi, n_per_side)
    x = 0.5 * (1.0 - np.cos(beta))
    yt = 5.0 * t * (
        0.2969 * np.sqrt(np.clip(x, 0.0, 1.0))
        - 0.1260 * x
        - 0.3516 * x**2
        + 0.2843 * x**3
        - 0.1036 * x**4
    )
    if m > 0.0 and 0.0 < p < 1.0:
        yc = np.where(
            x < p,
            m / (p * p) * (2.0 * p * x - x * x),
            m / ((1.0 - p) ** 2) * ((1.0 - 2.0 * p) + 2.0 * p * x - x * x),
        )
        dyc = np.where(
            x < p,
            2.0 * m / (p * p) * (p - x),
            2.0 * m / ((1.0 - p) ** 2) * (p - x),
        )
    else:
        yc = np.zeros_like(x)
        dyc = np.zeros_like(x)

    theta = np.arctan(dyc)
    xu = x - yt * np.sin(theta)
    zu = yc + yt * np.cos(theta)
    xl = x + yt * np.sin(theta)
    zl = yc - yt * np.cos(theta)

    # NeuralFoil expects standard Selig ordering: TE -> upper surface -> LE -> lower surface -> TE
    xs = np.concatenate([xu[::-1], xl[1:]])
    zs = np.concatenate([zu[::-1], zl[1:]])
    return np.column_stack([xs, zs])


def evaluate_airfoil_polar(
    naca_code: str,
    alphas_deg: list[float] | np.ndarray,
    reynolds: float = 1.0e6,
    model_size: str = "medium",
) -> dict[str, np.ndarray]:
    """Evaluate 2D section aerodynamic polar `(CL, CD, CM, analysis_confidence)` via NeuralFoil."""
    import neuralfoil as nf

    coords = _naca4_neuralfoil_coords(naca_code)
    alpha_arr = np.asarray(alphas_deg, dtype=float)
    res = nf.get_aero_from_coordinates(
        coordinates=coords,
        alpha=alpha_arr,
        Re=float(reynolds),
        model_size=model_size,
    )
    return {
        "alpha_deg": alpha_arr,
        "cl": np.asarray(res["CL"], dtype=float),
        "cd": np.asarray(res["CD"], dtype=float),
        "cm": np.asarray(res["CM"], dtype=float),
        "analysis_confidence": np.asarray(res["analysis_confidence"], dtype=float),
    }


def _evaluate_multi_element_wing(
    spec: dict[str, Any],
    velocity_ms: float,
    ride_heights_mm: list[float],
    yaw_angles_deg: list[float],
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Run NeuralFoil 2D section polars + 3D Prandtl/Hoerner/slot/ground-effect sweep."""
    main_cfg = spec.get("mainplane", {})
    flap_cfg = spec.get("flap", {})
    ep_cfg = spec.get("endplates", {})

    span_m = float(spec.get("span_mm", main_cfg.get("span_mm", 1100.0))) / 1000.0
    main_code = str(main_cfg.get("airfoil", "4415"))
    main_chord_m = float(main_cfg.get("chord_mm", 280.0)) / 1000.0
    main_aoa = float(main_cfg.get("aoa_deg", 6.0))
    inverted = bool(spec.get("inverted", True))

    has_flap = bool(flap_cfg.get("enabled", True)) and bool(flap_cfg)
    flap_code = str(flap_cfg.get("airfoil", "4412"))
    flap_chord_m = (float(flap_cfg.get("chord_mm", 150.0)) / 1000.0) if has_flap else 0.0
    flap_aoa = float(flap_cfg.get("aoa_deg", 22.0)) if has_flap else 0.0
    slot_gap_mm = float(flap_cfg.get("slot_gap_mm", 14.0)) if has_flap else 0.0
    overlap_mm = float(flap_cfg.get("overlap_mm", 18.0)) if has_flap else 0.0

    has_endplates = bool(ep_cfg.get("enabled", True))
    ep_height_m = (float(ep_cfg.get("height_mm", 260.0)) / 1000.0) if has_endplates else 0.0

    total_chord_m = max(0.05, main_chord_m + flap_chord_m - (overlap_mm / 1000.0 if has_flap else 0.0))
    planform_area_m2 = span_m * total_chord_m
    ar_geom = span_m / total_chord_m

    # Hoerner endplate effective aspect ratio correction
    ar_eff = ar_geom * (1.0 + 1.9 * (ep_height_m / max(span_m, 0.1))) if has_endplates else ar_geom
    oswald_e = 0.88 if has_endplates else 0.80

    # Reynolds numbers for mainplane and flap
    re_main = max(8.0e4, velocity_ms * main_chord_m / KINEMATIC_VISCOSITY_M2_S)
    re_flap = max(5.0e4, velocity_ms * max(flap_chord_m, 0.05) / KINEMATIC_VISCOSITY_M2_S)

    # 1. Mainplane 2D section aerodynamics via NeuralFoil
    # For an inverted downforce airfoil, pitching TE up corresponds to positive aerodynamic alpha
    main_polar = evaluate_airfoil_polar(main_code, [main_aoa], reynolds=re_main)
    cl_main_2d = float(main_polar["cl"][0])
    cd_main_2d = float(main_polar["cd"][0])
    cm_main_2d = float(main_polar["cm"][0])
    conf_main = float(main_polar["analysis_confidence"][0])

    # 2. Slotted flap 2D section aerodynamics + Smith (1975) circulation interaction model
    cl_flap_2d = 0.0
    cd_flap_2d = 0.0
    conf_flap = 1.0
    slot_eff = 1.0
    flap_stall_factor = 1.0

    if has_flap and flap_chord_m > 0.0:
        # Optimal slot gap ~ 2.5% - 4.5% of total chord energizes flap boundary layer
        gap_ratio = (slot_gap_mm / 1000.0) / total_chord_m
        opt_gap = 0.032
        slot_eff = math.exp(-((gap_ratio - opt_gap) / 0.045) ** 2)
        slot_eff = max(0.45, min(1.0, 0.55 + 0.45 * slot_eff))

        # Effective local inflow angle seen by flap is reduced by mainplane downwash (~45% of deflection)
        # while the high-energy slot jet delays flap separation up to ~36 deg geometric AoA.
        eff_flap_alpha = max(-5.0, min(18.0, 0.52 * (flap_aoa - main_aoa) + 4.0))
        flap_polar = evaluate_airfoil_polar(flap_code, [eff_flap_alpha], reynolds=re_flap)
        cl_flap_raw = float(flap_polar["cl"][0])
        cd_flap_raw = float(flap_polar["cd"][0])
        conf_flap = float(flap_polar["analysis_confidence"][0])

        # Additional circulation induced on mainplane & flap by multi-element dumping velocity
        camber_boost = 1.0 + 0.35 * slot_eff * math.sin(math.radians(max(0.0, flap_aoa - main_aoa)))
        # Progressive stall beyond ~36 deg flap AoA
        if flap_aoa > 36.0:
            over = flap_aoa - 36.0
            flap_stall_factor = max(0.35, 1.0 - 0.035 * over)
            stall_drag_add = 0.012 * (over**1.4)
        else:
            stall_drag_add = 0.0

        cl_flap_2d = cl_flap_raw * camber_boost * flap_stall_factor
        # Form drag rises smoothly with flap deflection sin^2(aoa) + slot wake interference
        cd_flap_2d = (
            cd_flap_raw
            + 0.22 * (math.sin(math.radians(max(0.0, flap_aoa))) ** 2)
            + stall_drag_add
        )
        # Mainplane also gains circulation from the flap's upwash/dumping effect
        cl_main_2d *= 1.0 + 0.22 * slot_eff * (flap_chord_m / total_chord_m) * math.sin(
            math.radians(max(0.0, flap_aoa))
        )

    # Combine chord-weighted 2D section lift & profile drag referenced to total_chord_m
    w_main = main_chord_m / total_chord_m
    w_flap = flap_chord_m / total_chord_m
    cl_2d_combined = cl_main_2d * w_main + cl_flap_2d * w_flap
    cd_profile_2d = cd_main_2d * w_main + cd_flap_2d * w_flap

    # Endplate skin-friction & interference drag referenced to wing planform area
    cd_endplates = 0.018 * (2.0 * ep_height_m * total_chord_m / max(planform_area_m2, 0.05)) if has_endplates else 0.0

    # 3. 3D Finite-Wing Prandtl Lifting-Line Correction
    # a_3D / a_2D = 1 / (1 + 2 / (e * AR_eff))
    finite_wing_factor = 1.0 / (1.0 + 2.0 / (oswald_e * max(ar_eff, 0.5)))
    cl_3d_base = cl_2d_combined * finite_wing_factor
    cd_induced_base = (cl_3d_base**2) / (math.pi * oswald_e * max(ar_eff, 0.5))
    cd_3d_base = cd_profile_2d + cd_induced_base + cd_endplates

    # Sign convention: negative CL = downforce when inverted=True
    cl_sign = -1.0 if inverted else 1.0

    # 4. Sweep over (ride_height_mm, yaw_deg)
    sweep_points: list[dict[str, Any]] = []
    cl_grid: list[list[float]] = []
    cd_grid: list[list[float]] = []
    min_conf = min(conf_main, conf_flap)

    # Wing height above ground (for rear wings, ground effect is weaker than front wings but real)
    wing_z_m = float(main_cfg.get("z_offset_mm", 620.0)) / 1000.0
    nominal_rh_mm = ride_heights_mm[len(ride_heights_mm) // 2] if ride_heights_mm else 35.0

    for rh_mm in ride_heights_mm:
        cl_row: list[float] = []
        cd_row: list[float] = []
        # Ground clearance ratio h/c: accounts for chassis ride height shift
        eff_h_m = max(0.05, wing_z_m + (rh_mm - nominal_rh_mm) / 1000.0)
        h_over_c = eff_h_m / total_chord_m
        # Smooth ground-effect suction amplification (higher when car squats closer to ground)
        ge_mult = 1.0 + 0.14 / ((h_over_c + 0.45) ** 2)
        ge_drag_mult = 1.0 + 0.05 / ((h_over_c + 0.45) ** 2)

        for yaw_deg in yaw_angles_deg:
            yaw_rad = math.radians(abs(yaw_deg))
            cos_y = math.cos(yaw_rad)
            sin_y = math.sin(yaw_rad)
            # Effective streamwise lift scales ~ cos^2(yaw); endplate crossflow adds drag
            cl_val = cl_sign * cl_3d_base * ge_mult * (cos_y**2)
            cd_val = cd_3d_base * ge_drag_mult * (cos_y**2) + 0.25 * (sin_y**2)
            l_over_d = (-cl_val) / max(cd_val, 1e-6)

            cl_row.append(round(cl_val, 6))
            cd_row.append(round(cd_val, 6))
            sweep_points.append(
                {
                    "ride_height_mm": float(rh_mm),
                    "yaw_deg": float(yaw_deg),
                    "velocity_ms": float(velocity_ms),
                    "cl": round(cl_val, 6),
                    "cd": round(cd_val, 6),
                    "cm": round(cm_main_2d, 6),
                    "l_over_d": round(l_over_d, 6),
                }
            )
        cl_grid.append(cl_row)
        cd_grid.append(cd_row)

    # Nominal point: middle ride height, 0 deg yaw
    nom_rh_idx = len(ride_heights_mm) // 2
    nom_yaw_idx = 0
    for idx, y in enumerate(yaw_angles_deg):
        if abs(y) < 1e-6:
            nom_yaw_idx = idx
            break

    nom_cl = cl_grid[nom_rh_idx][nom_yaw_idx]
    nom_cd = cd_grid[nom_rh_idx][nom_yaw_idx]
    nom_ld = round((-nom_cl) / max(nom_cd, 1e-6), 6)

    # Also verify section coordinates are valid
    _ = naca4_section_xy(main_code, n_per_side=12, inverted=inverted)

    polar_payload = {
        "solver": SOLVER_NAME,
        "velocity_ms": float(velocity_ms),
        "planform_area_m2": round(planform_area_m2, 6),
        "aspect_ratio_geom": round(ar_geom, 4),
        "aspect_ratio_effective": round(ar_eff, 4),
        "reynolds_main": round(re_main, 1),
        "reynolds_flap": round(re_flap, 1),
        "slot_efficiency": round(slot_eff, 4),
        "flap_stall_factor": round(flap_stall_factor, 4),
        "ride_heights_mm": [float(r) for r in ride_heights_mm],
        "yaw_angles_deg": [float(y) for y in yaw_angles_deg],
        "cl_grid": cl_grid,
        "cd_grid": cd_grid,
        "nominal": {
            "cl": nom_cl,
            "cd": nom_cd,
            "l_over_d": nom_ld,
            "downforce_n_at_v": round(
                0.5 * AIR_DENSITY_KG_M3 * velocity_ms**2 * planform_area_m2 * (-nom_cl), 3
            ),
            "drag_n_at_v": round(
                0.5 * AIR_DENSITY_KG_M3 * velocity_ms**2 * planform_area_m2 * nom_cd, 3
            ),
        },
        "points": sweep_points,
    }

    residuals_payload = {
        "solver": SOLVER_NAME,
        "converged": bool(min_conf > 0.35),
        "residual_p_final": 1.0e-6,
        "analysis_confidence_min": round(min_conf, 4),
        "iterations": 1,
    }
    return polar_payload, residuals_payload


def run_aero_fast_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute the fast-fidelity `neuralfoil_vlm` aero pipeline stage."""
    spec_path = ctx.inputs.get("spec")
    if spec_path is None:
        raise ValueError("aero stage (neuralfoil_vlm) requires a 'spec' wing YAML input")
    spec = yaml.safe_load(spec_path.read_text()) or {}

    velocity_ms = float(ctx.params.get("velocity_ms", 30.0))
    ride_heights_mm = [float(x) for x in ctx.params.get("ride_heights_mm", [25.0, 35.0, 45.0])]
    yaw_angles_deg = [float(x) for x in ctx.params.get("yaw_angles_deg", [0.0, 5.0])]

    polar_payload, residuals_payload = _evaluate_multi_element_wing(
        spec, velocity_ms, ride_heights_mm, yaw_angles_deg
    )

    polar_out = ctx.outputs.get("polar")
    residuals_out = ctx.outputs.get("residuals")
    if polar_out is not None:
        polar_out.parent.mkdir(parents=True, exist_ok=True)
        polar_out.write_text(json.dumps(polar_payload, indent=2) + "\n")
    if residuals_out is not None:
        residuals_out.parent.mkdir(parents=True, exist_ok=True)
        residuals_out.write_text(json.dumps(residuals_payload, indent=2) + "\n")

    nom = polar_payload["nominal"]
    metrics = {
        "cl": float(nom["cl"]),
        "cd": float(nom["cd"]),
        "l_over_d": float(nom["l_over_d"]),
        "downforce_n": float(nom["downforce_n_at_v"]),
        "drag_n": float(nom["drag_n_at_v"]),
        "planform_area_m2": float(polar_payload["planform_area_m2"]),
        "converged": bool(residuals_payload["converged"]),
        "residual_p_final": float(residuals_payload["residual_p_final"]),
        "analysis_confidence": float(residuals_payload["analysis_confidence_min"]),
    }

    return WorkerResult(
        metrics=metrics,
        solver_name=SOLVER_NAME,
        solver_version=SOLVER_VERSION,
        solver_digest=SOLVER_DIGEST,
        mesh_cells=0,
        atr_units=0.02,
    )
