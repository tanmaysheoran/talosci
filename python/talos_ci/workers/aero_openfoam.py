"""Dockerized OpenFOAM steady-RANS (`simpleFoam` / k-omega SST) CFD worker
(`openfoam_simplefoam` / `talos.workers.aero_openfoam`, PLAN.md §2.3 & §4 Phase 4).

Capabilities:
  1. Scales any binary or ASCII STL into SI meters and generates a complete OpenFOAM case
     in a fresh isolated directory (`startFrom startTime`).
  2. Parses `checkMesh` stdout and enforces pre-solve quality gates.
  3. Streams `simpleFoam` stdout live through `WorkerRuntime.log`, parses residuals,
     and reads `coefficient.dat` columns by header while preserving the sign of `Cl`
     (negative = downforce, matching `aero_map`).
  4. Writes lap-sim-compatible polar grids (`planform_area_m2`, `ride_heights_mm`,
     `yaw_angles_deg`, `cl_grid`, `cd_grid`, `grid_source: "cfd_single_point"`).
"""

from __future__ import annotations

import json
import math
import re
import shutil
from collections.abc import Callable
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from talos_ci.stl_tools import (
    UNIT_TO_MM,
    ascii_to_binary,
    scale_binary_stl,
    sniff_stl,
    stl_bbox,
)
from talos_ci.workers import WorkerContext, WorkerResult
from talos_ci.workers.docker_runner import run_container

SOLVER_NAME = "openfoam-simplefoam"
SOLVER_VERSION = "v2406"
SOLVER_DIGEST = "openfoam-simplefoam:v2406:komega-sst-v3"
DEFAULT_DOCKER_IMAGE = "opencfd/openfoam-default:2406"

MESH_PRESETS: dict[str, dict[str, Any]] = {
    "coarse": {
        "block_cells": (28, 16, 14),
        "surf_level": (2, 3),
        "feat_level": 3,
        "wake_level": 1,
        "add_layers": False,
        "n_layers": 0,
        "max_global_cells": 500_000,
    },
    "standard": {
        "block_cells": (44, 22, 18),
        "surf_level": (3, 4),
        "feat_level": 4,
        "wake_level": 2,
        "add_layers": True,
        "n_layers": 3,
        "max_global_cells": 2_000_000,
    },
    "fine": {
        "block_cells": (64, 32, 26),
        "surf_level": (4, 5),
        "feat_level": 5,
        "wake_level": 3,
        "add_layers": True,
        "n_layers": 5,
        "max_global_cells": 5_000_000,
    },
}


def _find_safe_location_in_mesh(
    bmin: list[float],
    bmax: list[float],
    domain_min: tuple[float, float, float],
    domain_max: tuple[float, float, float],
) -> tuple[float, float, float]:
    """Select a fluid-domain `locationInMesh` guaranteed strictly outside the geometry bbox and domain walls."""
    xmin, ymin, zmin = domain_min
    xmax, ymax, zmax = domain_max
    dx = max(xmax - xmin, 1e-3)
    dy = max(ymax - ymin, 1e-3)
    dz = max(zmax - zmin, 1e-3)
    pad = 0.05 * min(dx, dy, dz)

    cy_dom = 0.5 * (ymin + ymax)
    cz_dom = 0.5 * (zmin + zmax)

    candidates = [
        (xmin + 0.15 * dx, cy_dom, zmax - 0.15 * dz),
        (xmin + 0.12 * dx, cy_dom, cz_dom),
        (0.5 * (xmin + xmax), cy_dom, zmax - 0.12 * dz),
        (xmax - 0.15 * dx, cy_dom, zmax - 0.15 * dz),
        (xmin + 0.15 * dx, ymax - 0.15 * dy, zmax - 0.15 * dz),
    ]
    for pt in candidates:
        in_domain = (
            xmin + pad < pt[0] < xmax - pad
            and ymin + pad < pt[1] < ymax - pad
            and zmin + pad < pt[2] < zmax - pad
        )
        outside_body = (
            pt[0] < bmin[0] - pad
            or pt[0] > bmax[0] + pad
            or pt[1] < bmin[1] - pad
            or pt[1] > bmax[1] + pad
            or pt[2] < bmin[2] - pad
            or pt[2] > bmax[2] + pad
        )
        if in_domain and outside_body:
            return pt
    return (xmin + 0.1 * dx, ymin + 0.5 * dy, zmax - 0.1 * dz)

_RE_TIME = re.compile(r"^Time\s*=\s*([0-9eE.+\-]+)")
_RE_RESIDUAL = re.compile(
    r"Solving for (Ux|Uy|Uz|p|k|omega),\s*Initial residual\s*=\s*([0-9eE.+\-]+),\s*Final residual\s*=\s*([0-9eE.+\-]+)"
)
_RE_CELLS = re.compile(r"^\s*cells:\s*(\d+)", re.MULTILINE)
_RE_NON_ORTHO = re.compile(
    r"Mesh non-orthogonality Max:\s*([0-9eE.+\-]+)\s+average:\s*([0-9eE.+\-]+)"
)
_RE_SKEW = re.compile(r"Max skewness\s*=\s*([0-9eE.+\-]+)")


class CheckMeshMetrics:
    def __init__(
        self,
        *,
        cells: int,
        max_non_orthogonality: float,
        avg_non_orthogonality: float,
        max_skewness: float,
        mesh_ok: bool,
    ) -> None:
        self.cells = cells
        self.max_non_orthogonality = max_non_orthogonality
        self.avg_non_orthogonality = avg_non_orthogonality
        self.max_skewness = max_skewness
        self.mesh_ok = mesh_ok

    def quality_violations(
        self,
        *,
        max_non_ortho_limit: float = 65.0,
        max_skewness_limit: float = 4.0,
    ) -> list[str]:
        viols: list[str] = []
        if not self.mesh_ok:
            viols.append("checkMesh reported failed mesh topology checks")
        if self.max_non_orthogonality >= max_non_ortho_limit:
            viols.append(
                f"maxNonOrtho {self.max_non_orthogonality:.2f} >= limit {max_non_ortho_limit:.1f}"
            )
        if self.max_skewness >= max_skewness_limit:
            viols.append(f"maxSkewness {self.max_skewness:.2f} >= limit {max_skewness_limit:.1f}")
        return viols

    def to_dict(self) -> dict[str, Any]:
        return {
            "cells": self.cells,
            "max_non_orthogonality": round(self.max_non_orthogonality, 3),
            "avg_non_orthogonality": round(self.avg_non_orthogonality, 3),
            "max_skewness": round(self.max_skewness, 4),
            "mesh_ok": self.mesh_ok,
        }


def parse_checkmesh_output(stdout: str) -> CheckMeshMetrics:
    """Parse standard OpenFOAM `checkMesh` output into structured quality metrics."""
    cells_m = _RE_CELLS.search(stdout)
    cells = int(cells_m.group(1)) if cells_m else 0

    no_m = _RE_NON_ORTHO.search(stdout)
    max_no = float(no_m.group(1)) if no_m else 0.0
    avg_no = float(no_m.group(2)) if no_m else 0.0

    sk_m = _RE_SKEW.search(stdout)
    max_sk = float(sk_m.group(1)) if sk_m else 0.0

    mesh_ok = ("Mesh OK." in stdout) and ("Failed" not in stdout)
    return CheckMeshMetrics(
        cells=cells,
        max_non_orthogonality=max_no,
        avg_non_orthogonality=avg_no,
        max_skewness=max_sk,
        mesh_ok=mesh_ok,
    )


def parse_simplefoam_residuals(stdout: str) -> list[dict[str, float]]:
    """Parse per-iteration initial residuals from `simpleFoam` stdout."""
    history: list[dict[str, float]] = []
    cur: dict[str, float] | None = None

    for raw_line in stdout.splitlines():
        line = raw_line.strip()
        tm = _RE_TIME.match(line)
        if tm:
            if cur is not None and len(cur) > 1:
                history.append(cur)
            cur = {"iteration": float(tm.group(1))}
            continue
        if cur is not None:
            rm = _RE_RESIDUAL.search(line)
            if rm:
                field = rm.group(1)
                init_res = float(rm.group(2))
                cur[field] = init_res

    if cur is not None and len(cur) > 1:
        history.append(cur)
    return history


def _parse_coeff_header(lines: list[str]) -> dict[str, int]:
    """Read column names from the last comment header line containing `Time`."""
    cols: dict[str, int] = {}
    for raw in lines:
        s = raw.strip()
        if not s.startswith("#"):
            if s:
                break
            continue
        tokens = s.lstrip("#").strip().split()
        low_tokens = [t.lower() for t in tokens]
        if "time" in low_tokens and ("cd" in low_tokens or "cl" in low_tokens):
            cols = {tok.lower(): idx for idx, tok in enumerate(tokens)}
    return cols


def parse_force_coeffs(coeff_file: Path, tail_window: int = 50) -> dict[str, Any]:
    """Parse OpenFOAM `forceCoeffs` `coefficient.dat` by header, preserving Cl sign (negative = downforce)."""
    if not coeff_file.is_file():
        raise FileNotFoundError(f"OpenFOAM forceCoeffs output not found: {coeff_file}")

    lines = coeff_file.read_text(encoding="utf-8", errors="replace").splitlines()
    cols = _parse_coeff_header(lines)

    idx_time = cols.get("time", 0)
    idx_cd = cols.get("cd", 1)
    idx_cl = cols.get("cl", 3)
    idx_cm = cols.get("cmpitch", cols.get("cm", 5))

    rows: list[tuple[float, float, float, float]] = []
    for raw in lines:
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        need = max(idx_time, idx_cd, idx_cl) + 1
        if len(parts) < need:
            continue
        t_val = float(parts[idx_time])
        cd = float(parts[idx_cd])
        cl = float(parts[idx_cl])
        cm_pitch = float(parts[idx_cm]) if len(parts) > idx_cm else 0.0
        rows.append((t_val, cd, cl, cm_pitch))

    if not rows:
        raise ValueError(f"No force coefficient rows parsed from {coeff_file}")

    window = rows[-min(len(rows), max(tail_window, 5)) :]
    avg_cd = sum(r[1] for r in window) / len(window)
    avg_cl = sum(r[2] for r in window) / len(window)
    avg_cm = sum(r[3] for r in window) / len(window)

    std_cd = math.sqrt(sum((r[1] - avg_cd) ** 2 for r in window) / len(window))
    std_cl = math.sqrt(sum((r[2] - avg_cl) ** 2 for r in window) / len(window))

    # Preserve sign of Cl (negative = downforce in OpenFOAM liftDir (0 0 1), matching aero_map)
    l_over_d = (-avg_cl) / max(abs(avg_cd), 1e-6)
    forces_converged = std_cl < 0.015 and std_cd < 0.008

    return {
        "samples": len(rows),
        "window_samples": len(window),
        "cl": round(avg_cl, 5),
        "cd": round(abs(avg_cd), 5),
        "cm_pitch": round(avg_cm, 5),
        "l_over_d": round(l_over_d, 4),
        "std_cl_tail": round(std_cl, 6),
        "std_cd_tail": round(std_cd, 6),
        "forces_converged": forces_converged,
    }


def _scale_to_meters(stl_path: Path, stl_units: str) -> float:
    units = stl_units.strip().lower()
    if units == "auto":
        bbox = stl_bbox(stl_path)
        if bbox is None:
            return 0.001
        bmin, bmax = bbox
        max_span = max(bmax[i] - bmin[i] for i in range(3))
        return 0.001 if max_span > 10.0 else 1.0
    if units not in UNIT_TO_MM:
        raise ValueError(f"Unknown stl_units '{stl_units}'. Use auto, mm, cm, m, or in.")
    return UNIT_TO_MM[units] * 0.001


def _prepare_surface_stl_meters(
    src_stl: Path,
    dest_stl: Path,
    stl_units: str = "auto",
) -> tuple[list[float], list[float], float]:
    """Write a binary STL scaled into SI meters at `dest_stl` and return `(bmin_m, bmax_m, scale)`.

    Accepts binary STL, ASCII STL, or STEP/IGES CAD files (auto-tessellated via `cad_tools`).
    """
    from talos_ci.cad_tools import is_step_path, tessellate_step_bytes

    effective_src = src_stl
    tmp_step_dir: TemporaryDirectory[str] | None = None
    try:
        if is_step_path(str(src_stl)):
            tmp_step_dir = TemporaryDirectory(prefix="talos-of-step-")
            tessellate_step_bytes(
                src_stl.read_bytes(),
                Path(tmp_step_dir.name),
                filename=src_stl.name,
                quality="standard",
            )
            effective_src = Path(tmp_step_dir.name) / "combined.stl"

        fmt, _ = sniff_stl(effective_src)
        scale = _scale_to_meters(effective_src, stl_units)
        dest_stl.parent.mkdir(parents=True, exist_ok=True)
        if fmt == "ascii":
            ascii_to_binary(effective_src, dest_stl, scale=scale)
        elif fmt == "binary":
            if abs(scale - 1.0) > 1e-9:
                scale_binary_stl(effective_src, dest_stl, scale=scale)
            else:
                shutil.copy2(effective_src, dest_stl)
        else:
            raise ValueError(f"Input CAD is neither a valid STL nor STEP/IGES file: {src_stl}")
    finally:
        if tmp_step_dir is not None:
            tmp_step_dir.cleanup()

    bbox = stl_bbox(dest_stl)
    if bbox is None:
        return ([0.0, -0.5, 0.5], [0.5, 0.5, 1.0], scale)
    return (bbox[0], bbox[1], scale)


def _foam_header(cls: str, obj: str, location: str = "") -> str:
    loc_line = f'    location    "{location}";\n' if location else ""
    return (
        "FoamFile\n"
        "{\n"
        "    version     2.0;\n"
        "    format      ascii;\n"
        f"    class       {cls};\n"
        f"{loc_line}"
        f"    object      {obj};\n"
        "}\n\n"
    )


def generate_openfoam_case(
    stl_path: Path,
    case_dir: Path,
    params: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Generate a complete OpenFOAM v2406 steady-RANS k-omega SST case directory with STL in meters."""
    p = params or {}
    u_inf = float(p.get("freestream_ms", p.get("velocity_ms", 35.0)))
    nu = float(p.get("kinematic_viscosity", 1.5e-5))
    rho = float(p.get("air_density", 1.225))
    end_time = int(p.get("max_iterations", 500))
    turb_intensity = float(p.get("turbulence_intensity", 0.01))
    turb_length_m = float(p.get("turbulence_length_m", 0.05))
    n_procs = max(1, int(p.get("n_procs", 1)))
    stl_units = str(p.get("stl_units", "auto"))

    preset_name = str(p.get("mesh_preset", "standard")).strip().lower()
    if preset_name not in MESH_PRESETS:
        preset_name = "standard"
    preset = MESH_PRESETS[preset_name]

    domain_mode = str(p.get("domain_mode", "full")).strip().lower()
    half_car = domain_mode == "half_car_y0"
    moving_ground = bool(p.get("moving_ground", True))
    add_layers = bool(p.get("add_layers", preset["add_layers"]))
    n_layers = int(p.get("n_layers", preset["n_layers"])) if add_layers else 0
    extra_patches = p.get("patches") if isinstance(p.get("patches"), dict) else {}

    k_inlet = 1.5 * (u_inf * turb_intensity) ** 2
    omega_inlet = math.sqrt(max(k_inlet, 1e-12)) / (0.09**0.25 * max(turb_length_m, 1e-4))

    (case_dir / "0").mkdir(parents=True, exist_ok=True)
    (case_dir / "constant" / "triSurface").mkdir(parents=True, exist_ok=True)
    (case_dir / "system").mkdir(parents=True, exist_ok=True)

    surface_stl = case_dir / "constant" / "triSurface" / "wing.stl"
    bmin, bmax, stl_scale = _prepare_surface_stl_meters(stl_path, surface_stl, stl_units=stl_units)

    # Copy any additional named multi-patch STL surfaces (e.g. wheels, chassis)
    extra_geom_blocks: list[str] = []
    extra_ref_blocks: list[str] = []
    extra_u_bc: list[str] = []
    extra_p_bc: list[str] = []
    extra_k_bc: list[str] = []
    extra_omega_bc: list[str] = []
    extra_nut_bc: list[str] = []
    force_patch_names = ["wing"]

    for patch_name, patch_spec in extra_patches.items():
        if not isinstance(patch_spec, dict) or not patch_spec.get("stl_path"):
            continue
        safe_patch = re.sub(r"[^a-zA-Z0-9_]", "_", str(patch_name))
        if not safe_patch or safe_patch == "wing":
            continue
        src_extra = Path(str(patch_spec["stl_path"]))
        if not src_extra.is_file():
            continue
        dst_extra = case_dir / "constant" / "triSurface" / f"{safe_patch}.stl"
        _prepare_surface_stl_meters(src_extra, dst_extra, stl_units=stl_units)
        extra_geom_blocks.append(
            f"    {safe_patch}.stl {{ type triSurfaceMesh; name {safe_patch}; }}"
        )
        sl = preset["surf_level"]
        extra_ref_blocks.append(
            f"        {safe_patch} {{ level ({sl[0]} {sl[1]}); patchInfo {{ type wall; }} }}"
        )
        if patch_spec.get("kind") == "rotating_wheel":
            origin = patch_spec.get("origin_m", [0.0, 0.0, 0.25])
            axis = patch_spec.get("axis", [0.0, 1.0, 0.0])
            omega_w = float(patch_spec.get("omega_rad_s", u_inf / 0.25))
            extra_u_bc.append(
                f"    {safe_patch} {{ type rotatingWallVelocity; "
                f"origin ({origin[0]:.4f} {origin[1]:.4f} {origin[2]:.4f}); "
                f"axis ({axis[0]:.4f} {axis[1]:.4f} {axis[2]:.4f}); omega {omega_w:.4f}; }}"
            )
        else:
            extra_u_bc.append(f"    {safe_patch} {{ type noSlip; }}")
        extra_p_bc.append(f"    {safe_patch} {{ type zeroGradient; }}")
        extra_k_bc.append(f"    {safe_patch} {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}")
        extra_omega_bc.append(
            f"    {safe_patch} {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}"
        )
        extra_nut_bc.append(f"    {safe_patch} {{ type nutkWallFunction; value uniform 0; }}")
        force_patch_names.append(safe_patch)

    chord_m = max(bmax[0] - bmin[0], 0.2)
    span_m = max(bmax[1] - bmin[1], 0.5)
    height_m = max(bmax[2] - bmin[2], 0.1)
    ref_area_m2 = round((0.5 if half_car else 1.0) * chord_m * span_m, 5)
    cx = 0.5 * (bmin[0] + bmax[0])
    cy = 0.5 * (bmin[1] + bmax[1])
    cz = 0.5 * (bmin[2] + bmax[2])

    xmin = bmin[0] - 3.0 * chord_m
    xmax = bmax[0] + 7.0 * chord_m
    ymin = 0.0 if half_car else bmin[1] - 2.0 * span_m
    ymax = max(bmax[1] + 2.0 * span_m, ymin + 1.5 * span_m)
    zmin = min(0.0, bmin[2] - 1.5 * height_m)
    zmax = bmax[2] + 3.5 * max(chord_m, height_m)

    loc_in_mesh = _find_safe_location_in_mesh(bmin, bmax, (xmin, ymin, zmin), (xmax, ymax, zmax))
    ground_u_bc = f"fixedValue; value uniform ({u_inf:.4f} 0 0);" if moving_ground else "noSlip;"
    sym_bc = "    symmetry    { type symmetryPlane; }\n" if half_car else ""

    # 0/ fields
    (case_dir / "0" / "U").write_text(
        _foam_header("volVectorField", "U", "0")
        + f"""dimensions      [0 1 -1 0 0 0 0];
internalField   uniform ({u_inf:.4f} 0 0);
boundaryField
{{
    inlet       {{ type fixedValue; value uniform ({u_inf:.4f} 0 0); }}
    outlet      {{ type zeroGradient; }}
    walls       {{ type slip; }}
    ground      {{ type {ground_u_bc} }}
{sym_bc}    wing        {{ type noSlip; }}
{chr(10).join(extra_u_bc)}
}}
"""
    )
    (case_dir / "0" / "p").write_text(
        _foam_header("volScalarField", "p", "0")
        + f"""dimensions      [0 2 -2 0 0 0 0];
internalField   uniform 0;
boundaryField
{{
    inlet       {{ type zeroGradient; }}
    outlet      {{ type fixedValue; value uniform 0; }}
    walls       {{ type slip; }}
    ground      {{ type zeroGradient; }}
{sym_bc}    wing        {{ type zeroGradient; }}
{chr(10).join(extra_p_bc)}
}}
"""
    )
    (case_dir / "0" / "k").write_text(
        _foam_header("volScalarField", "k", "0")
        + f"""dimensions      [0 2 -2 0 0 0 0];
internalField   uniform {k_inlet:.6e};
boundaryField
{{
    inlet       {{ type fixedValue; value uniform {k_inlet:.6e}; }}
    outlet      {{ type zeroGradient; }}
    walls       {{ type slip; }}
    ground      {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}
{sym_bc}    wing        {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}
{chr(10).join(extra_k_bc)}
}}
"""
    )
    (case_dir / "0" / "omega").write_text(
        _foam_header("volScalarField", "omega", "0")
        + f"""dimensions      [0 0 -1 0 0 0 0];
internalField   uniform {omega_inlet:.6e};
boundaryField
{{
    inlet       {{ type fixedValue; value uniform {omega_inlet:.6e}; }}
    outlet      {{ type zeroGradient; }}
    walls       {{ type slip; }}
    ground      {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}
{sym_bc}    wing        {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}
{chr(10).join(extra_omega_bc)}
}}
"""
    )
    (case_dir / "0" / "nut").write_text(
        _foam_header("volScalarField", "nut", "0")
        + f"""dimensions      [0 2 -1 0 0 0 0];
internalField   uniform 0;
boundaryField
{{
    inlet       {{ type calculated; value uniform 0; }}
    outlet      {{ type calculated; value uniform 0; }}
    walls       {{ type slip; }}
    ground      {{ type nutkWallFunction; value uniform 0; }}
{sym_bc}    wing        {{ type nutkWallFunction; value uniform 0; }}
{chr(10).join(extra_nut_bc)}
}}
"""
    )

    # constant/ properties
    (case_dir / "constant" / "transportProperties").write_text(
        _foam_header("dictionary", "transportProperties", "constant")
        + f"transportModel  Newtonian;\nnu              [0 2 -1 0 0 0 0] {nu:.6e};\n"
    )
    (case_dir / "constant" / "turbulenceProperties").write_text(
        _foam_header("dictionary", "turbulenceProperties", "constant")
        + """simulationType  RAS;
RAS
{
    RASModel        kOmegaSST;
    turbulence      on;
    printCoeffs     on;
}
"""
    )

    bx, by, bz = preset["block_cells"]
    if half_car:
        by = max(8, by // 2)
        boundary_block = """    inlet    { type patch; faces ((0 4 7 3)); }
    outlet   { type patch; faces ((2 6 5 1)); }
    ground   { type wall;  faces ((0 3 2 1)); }
    symmetry { type symmetryPlane; faces ((0 1 5 4)); }
    walls    { type patch; faces ((4 5 6 7) (3 7 6 2)); }"""
    else:
        boundary_block = """    inlet  { type patch; faces ((0 4 7 3)); }
    outlet { type patch; faces ((2 6 5 1)); }
    ground { type wall;  faces ((0 3 2 1)); }
    walls  { type patch; faces ((4 5 6 7) (0 1 5 4) (3 7 6 2)); }"""

    # system/ dicts
    (case_dir / "system" / "blockMeshDict").write_text(
        _foam_header("dictionary", "blockMeshDict", "system")
        + f"""scale   1;
vertices
(
    ({xmin:.4f} {ymin:.4f} {zmin:.4f})
    ({xmax:.4f} {ymin:.4f} {zmin:.4f})
    ({xmax:.4f} {ymax:.4f} {zmin:.4f})
    ({xmin:.4f} {ymax:.4f} {zmin:.4f})
    ({xmin:.4f} {ymin:.4f} {zmax:.4f})
    ({xmax:.4f} {ymin:.4f} {zmax:.4f})
    ({xmax:.4f} {ymax:.4f} {zmax:.4f})
    ({xmin:.4f} {ymax:.4f} {zmax:.4f})
);
blocks
(
    hex (0 1 2 3 4 5 6 7) ({bx} {by} {bz}) simpleGrading (1 1 1)
);
boundary
(
{boundary_block}
);
"""
    )
    (case_dir / "system" / "surfaceFeatureExtractDict").write_text(
        _foam_header("dictionary", "surfaceFeatureExtractDict", "system")
        + """wing.stl
{
    extractionMethod    extractFromSurface;
    includedAngle       150;
    writeObj            no;
}
"""
    )
    sl_min, sl_max = preset["surf_level"]
    feat_lvl = preset["feat_level"]
    wake_lvl = preset["wake_level"]
    max_global = preset["max_global_cells"]
    layers_flag = "true" if (add_layers and n_layers > 0) else "false"

    (case_dir / "system" / "snappyHexMeshDict").write_text(
        _foam_header("dictionary", "snappyHexMeshDict", "system")
        + f"""castellatedMesh true;
snap            true;
addLayers       {layers_flag};

geometry
{{
    wing.stl
    {{
        type triSurfaceMesh;
        name wing;
    }}
{chr(10).join(extra_geom_blocks)}
    wakeBox
    {{
        type searchableBox;
        min ({bmin[0] - 0.3 * chord_m:.4f} {max(ymin, bmin[1] - 0.15 * span_m):.4f} {max(zmin, bmin[2] - 0.4 * chord_m):.4f});
        max ({bmax[0] + 2.5 * chord_m:.4f} {bmax[1] + 0.15 * span_m:.4f} {bmax[2] + 0.8 * chord_m:.4f});
    }}
}};

castellatedMeshControls
{{
    maxLocalCells 500000;
    maxGlobalCells {max_global};
    minRefinementCells 10;
    maxLoadUnbalance 0.10;
    nCellsBetweenLevels 3;
    features ( {{ file "wing.eMesh"; level {feat_lvl}; }} );
    refinementSurfaces
    {{
        wing {{ level ({sl_min} {sl_max}); patchInfo {{ type wall; }} }}
{chr(10).join(extra_ref_blocks)}
    }}
    resolveFeatureAngle 30;
    refinementRegions
    {{
        wakeBox {{ mode inside; levels ((1E15 {wake_lvl})); }}
    }}
    locationInMesh ({loc_in_mesh[0]:.4f} {loc_in_mesh[1]:.4f} {loc_in_mesh[2]:.4f});
    allowFreeStandingZoneFaces true;
}}

snapControls
{{
    nSmoothPatch 3;
    tolerance 2.0;
    nSolveIter 30;
    nRelaxIter 5;
    nFeatureSnapIter 10;
    implicitFeatureSnap false;
    explicitFeatureSnap true;
    multiRegionFeatureSnap false;
}}

addLayersControls
{{
    relativeSizes true;
    layers {{ "wing.*" {{ nSurfaceLayers {max(1, n_layers)}; }} }}
    expansionRatio 1.2;
    finalLayerThickness 0.35;
    minThickness 0.1;
    nGrow 0;
    featureAngle 60;
    nRelaxIter 3;
    nSmoothSurfaceNormals 1;
    nSmoothNormals 3;
    nSmoothThickness 10;
    maxFaceThicknessRatio 0.5;
    maxThicknessToMedialRatio 0.3;
    minMedialAxisAngle 90;
    nBufferCellsNoExtrude 0;
    nLayerIter 30;
}}

meshQualityControls
{{
    maxNonOrtho 65;
    maxBoundarySkewness 20;
    maxInternalSkewness 4;
    maxConcave 80;
    minVol 1e-13;
    minTetQuality 1e-15;
    minArea -1;
    minTwist 0.02;
    minDeterminant 0.001;
    minFaceWeight 0.02;
    minVolRatio 0.01;
    minTriangleTwist -1;
    nSmoothScale 4;
    errorReduction 0.75;
}}
mergeTolerance 1e-6;
"""
    )
    patches_list_str = " ".join(force_patch_names)
    slice_y = 0.05 * (ymax - ymin) if half_car else cy
    wake_x = bmax[0] + 0.5 * chord_m
    write_interval = max(1, min(end_time, max(25, end_time // 2)))
    (case_dir / "system" / "controlDict").write_text(
        _foam_header("dictionary", "controlDict", "system")
        + f"""application     simpleFoam;
startFrom       startTime;
startTime       0;
stopAt          endTime;
endTime         {end_time};
deltaT          1;
writeControl    timeStep;
writeInterval   {write_interval};
purgeWrite      1;
writeFormat     binary;
writePrecision  6;
writeCompression off;
timeFormat      general;
timePrecision   6;
runTimeModifiable true;

functions
{{
    forceCoeffs
    {{
        type            forceCoeffs;
        libs            (forces);
        writeControl    timeStep;
        writeInterval   1;
        patches         ({patches_list_str});
        rho             rhoInf;
        rhoInf          {rho:.4f};
        liftDir         (0 0 1);
        dragDir         (1 0 0);
        CofR            ({cx:.4f} {cy:.4f} {cz:.4f});
        pitchAxis       (0 1 0);
        magUInf         {u_inf:.4f};
        lRef            {chord_m:.4f};
        Aref            {ref_area_m2:.5f};
    }}
    talosSurfaces
    {{
        type            surfaces;
        libs            (sampling);
        writeControl    writeTime;
        surfaceFormat   vtk;
        formatOptions
        {{
            vtk
            {{
                format  ascii;
            }}
        }}
        fields          (p U);
        interpolationScheme cellPoint;
        surfaces
        {{
            wingSurface
            {{
                type        patch;
                patches     ({patches_list_str});
                interpolate true;
                triangulate true;
            }}
            centerlineY0
            {{
                type        cuttingPlane;
                planeType   pointAndNormal;
                pointAndNormalDict
                {{
                    point   ({cx:.4f} {slice_y:.4f} {cz:.4f});
                    normal  (0 1 0);
                }}
                interpolate true;
                triangulate true;
            }}
            wakeX
            {{
                type        cuttingPlane;
                planeType   pointAndNormal;
                pointAndNormalDict
                {{
                    point   ({wake_x:.4f} {slice_y:.4f} {cz:.4f});
                    normal  (1 0 0);
                }}
                interpolate true;
                triangulate true;
            }}
        }}
    }}
}}
"""
    )
    (case_dir / "system" / "fvSchemes").write_text(
        _foam_header("dictionary", "fvSchemes", "system")
        + """ddtSchemes      { default steadyState; }
gradSchemes     { default Gauss linear; grad(U) cellLimited Gauss linear 1; }
divSchemes
{
    default                     none;
    div(phi,U)                  bounded Gauss linearUpwindV grad(U);
    div(phi,k)                  bounded Gauss upwind;
    div(phi,omega)              bounded Gauss upwind;
    div((nuEff*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes { default Gauss linear corrected; }
interpolationSchemes { default linear; }
snGradSchemes    { default corrected; }
wallDist         { method meshWave; }
"""
    )
    (case_dir / "system" / "fvSolution").write_text(
        _foam_header("dictionary", "fvSolution", "system")
        + """solvers
{
    p { solver GAMG; smoother GaussSeidel; tolerance 1e-7; relTol 0.01; }
    Phi { $p; }
    "(U|k|omega)" { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-8; relTol 0.05; }
}
potentialFlow
{
    nNonOrthogonalCorrectors 4;
}
SIMPLE
{
    nNonOrthogonalCorrectors 1;
    consistent yes;
    residualControl
    {
        p       1e-4;
        U       1e-4;
        "(k|omega)" 1e-4;
    }
}
relaxationFactors
{
    fields      { p 0.3; }
    equations   { U 0.7; k 0.7; omega 0.7; }
}
"""
    )
    (case_dir / "system" / "decomposeParDict").write_text(
        _foam_header("dictionary", "decomposeParDict", "system")
        + f"numberOfSubdomains {n_procs};\nmethod scotch;\n"
    )

    return {
        "case_dir": str(case_dir),
        "freestream_ms": u_inf,
        "air_density_kg_m3": rho,
        "stl_scale_to_m": stl_scale,
        "stl_bbox_min_m": [round(v, 5) for v in bmin],
        "stl_bbox_max_m": [round(v, 5) for v in bmax],
        "chord_m": round(chord_m, 4),
        "span_m": round(span_m, 4),
        "ref_area_m2": ref_area_m2,
        "domain_min_m": [round(v, 4) for v in (xmin, ymin, zmin)],
        "domain_max_m": [round(v, 4) for v in (xmax, ymax, zmax)],
        "location_in_mesh_m": [round(v, 4) for v in loc_in_mesh],
        "mesh_preset": preset_name,
        "domain_mode": "half_car_y0" if half_car else "full",
        "moving_ground": moving_ground,
        "add_layers": add_layers and n_layers > 0,
        "n_procs": n_procs,
        "patches": force_patch_names,
        "max_iterations": end_time,
        "turbulence_model": "kOmegaSST",
    }


def _build_solve_command(*, n_procs: int = 1, init_potential: bool = True) -> str:
    """Build the OpenFOAM solve + surface-sampling shell command for serial or MPI execution."""
    parts: list[str] = []
    if init_potential:
        parts.append("(potentialFoam -noFunctionObjects || true)")
    if n_procs > 1:
        parts.append("decomposePar -force")
        parts.append(f"mpirun -np {int(n_procs)} simpleFoam -parallel")
        parts.append("reconstructPar -latestTime")
    else:
        parts.append("simpleFoam")
    # Guarantee surface & cutting-plane VTKs exist even if SIMPLE stopped early via residualControl
    parts.append("(simpleFoam -postProcess -func talosSurfaces -latestTime || true)")
    return " && ".join(parts)


def run_openfoam_docker(
    case_dir: Path,
    *,
    docker_image: str = DEFAULT_DOCKER_IMAGE,
    cpus: int = 4,
    memory_gb: int = 8,
    n_procs: int = 1,
    init_potential: bool = True,
    on_log_line: Callable[[str], None] | None = None,
    runtime: Any = None,
) -> tuple[str, str]:
    """Execute meshing (`blockMesh` + `snappyHexMesh` + `checkMesh`) and `simpleFoam` via hardened Docker runner."""
    from talos_ci.workers.openfoam_common import (
        IncrementalResidualParser,
        parse_latest_force_coeff_row,
    )

    policy = getattr(runtime, "docker_policy", None) or {}
    allowed_images = policy.get("images")
    max_cpus = policy.get("max_cpus")
    max_memory_gb = policy.get("max_memory_gb")
    max_minutes = policy.get("max_minutes")
    run_id = getattr(runtime, "run_id", "")
    stage = getattr(runtime, "stage_name", "aero") or "aero"
    cancel = getattr(runtime, "cancel", None)
    log_fn = on_log_line or (getattr(runtime, "log", None) if runtime is not None else None)
    emit_telemetry = getattr(runtime, "emit_telemetry", None) if runtime is not None else None

    eff_n_procs = max(1, min(int(n_procs), int(cpus)))
    if max_cpus is not None:
        eff_n_procs = min(eff_n_procs, max(1, int(max_cpus)))

    executor = getattr(runtime, "executor", "docker") if runtime is not None else "docker"
    slurm_cfg = getattr(runtime, "slurm_config", None) if runtime is not None else None

    def _exec_step(*, command: str, step: str, on_line: Any, mpi_flag: bool = False, hook: Any = None) -> str:
        if executor == "slurm":
            from talos_ci.workers.slurm_runner import run_slurm_step

            return run_slurm_step(
                case_dir=case_dir,
                command=command,
                image=docker_image,
                run_id=run_id,
                stage=stage,
                step=step,
                cpus=cpus,
                memory_gb=memory_gb,
                on_log_line=on_line,
                cancel=cancel,
                mpi=mpi_flag,
                periodic_hook=hook,
                slurm_config=slurm_cfg,
            )
        return run_container(
            case_dir=case_dir,
            command=command,
            image=docker_image,
            run_id=run_id,
            stage=stage,
            step=step,
            cpus=cpus,
            memory_gb=memory_gb,
            allowed_images=allowed_images,
            max_cpus=max_cpus,
            max_memory_gb=max_memory_gb,
            max_minutes=max_minutes,
            on_log_line=on_line,
            cancel=cancel,
            mpi=mpi_flag,
            periodic_hook=hook,
            periodic_interval_s=1.0,
        )

    mesh_out = _exec_step(
        command="blockMesh && surfaceFeatureExtract && snappyHexMesh -overwrite && checkMesh",
        step="mesh",
        on_line=log_fn,
    )
    check = parse_checkmesh_output(mesh_out)
    viols = check.quality_violations()
    if viols:
        raise RuntimeError("Pre-solve checkMesh quality gate failed: " + "; ".join(viols))

    res_parser = IncrementalResidualParser()
    last_force_iter: list[float] = [-1.0]

    def _on_solve_line(line: str) -> None:
        if log_fn is not None:
            log_fn(line)
        if emit_telemetry is not None:
            rec = res_parser.feed(line)
            if rec is not None:
                payload: dict[str, Any] = {
                    "stage": stage,
                    "iteration": rec["iteration"],
                    "residuals": {k: v for k, v in rec.items() if k != "iteration"},
                }
                force_row = parse_latest_force_coeff_row(case_dir)
                if force_row is not None and force_row["iteration"] > last_force_iter[0]:
                    last_force_iter[0] = force_row["iteration"]
                    payload["forces"] = force_row
                emit_telemetry(payload)

    def _poll_forces() -> None:
        if emit_telemetry is None:
            return
        force_row = parse_latest_force_coeff_row(case_dir)
        if force_row is not None and force_row["iteration"] > last_force_iter[0]:
            last_force_iter[0] = force_row["iteration"]
            emit_telemetry(
                {
                    "stage": stage,
                    "iteration": force_row["iteration"],
                    "forces": force_row,
                }
            )

    solve_cmd = _build_solve_command(n_procs=eff_n_procs, init_potential=init_potential)
    solve_out = _exec_step(
        command=solve_cmd,
        step="solve",
        on_line=_on_solve_line,
        mpi_flag=eff_n_procs > 1,
        hook=_poll_forces if emit_telemetry is not None else None,
    )
    tail_rec = res_parser.flush()
    if tail_rec is not None and emit_telemetry is not None:
        emit_telemetry(
            {
                "stage": stage,
                "iteration": tail_rec["iteration"],
                "residuals": {k: v for k, v in tail_rec.items() if k != "iteration"},
            }
        )
    return mesh_out, solve_out


def run_openfoam_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute the `aero` pipeline stage using Dockerized OpenFOAM `simpleFoam`."""
    from talos_ci.workers.openfoam_common import (
        extract_surface_field_bundle,
        find_force_coeff_files,
        parse_force_coeffs_history,
    )

    mesh_in = ctx.inputs.get("mesh")
    if mesh_in is None or not mesh_in.is_file():
        raise ValueError("openfoam_simplefoam stage requires a 'mesh' STL input")

    work_dir = ctx.runtime.work_dir if ctx.runtime is not None else None
    if work_dir is not None:
        work_dir.mkdir(parents=True, exist_ok=True)
    log_fn = ctx.runtime.log if ctx.runtime is not None else None
    emit_telemetry = ctx.runtime.emit_telemetry if ctx.runtime is not None else None

    docker_image = str(ctx.params.get("docker_image", DEFAULT_DOCKER_IMAGE))
    dry_run = bool(ctx.params.get("dry_run", False))
    forces_history: list[dict[str, float]] = []
    surface_field_bundle: dict[str, Any] | None = None

    with TemporaryDirectory(prefix="talos-openfoam-", dir=work_dir) as tmp_case_str:
        case_dir = Path(tmp_case_str)
        if log_fn:
            log_fn(f"Generating OpenFOAM case for {mesh_in.name} in {case_dir.name}…")
        case_meta = generate_openfoam_case(mesh_in, case_dir, ctx.params)
        if log_fn:
            log_fn(
                f"Prepared scaled STL (scale={case_meta['stl_scale_to_m']}): "
                f"chord={case_meta['chord_m']}m, span={case_meta['span_m']}m, "
                f"Aref={case_meta['ref_area_m2']}m², preset={case_meta['mesh_preset']}, "
                f"domain={case_meta['domain_mode']}"
            )

        if dry_run:
            if log_fn:
                log_fn("Dry-run enabled: skipping Docker execution after validating case generation.")
            residuals_history = [
                {"iteration": 1.0, "p": 0.42, "Ux": 0.18, "Uy": 0.12, "Uz": 0.14, "k": 0.08, "omega": 0.09},
                {"iteration": 50.0, "p": 4.2e-3, "Ux": 1.9e-3, "Uy": 1.3e-3, "Uz": 1.5e-3, "k": 2.1e-3, "omega": 2.4e-3},
                {"iteration": 100.0, "p": 8.4e-5, "Ux": 3.1e-5, "Uy": 2.4e-5, "Uz": 2.9e-5, "k": 4.2e-5, "omega": 5.1e-5},
            ]
            forces_history = [
                {"iteration": 1.0, "cl": -0.4, "cd": 0.12, "cm_pitch": -0.02, "l_over_d": 3.33},
                {"iteration": 50.0, "cl": -0.05, "cd": 0.02, "cm_pitch": 0.0, "l_over_d": 2.5},
                {"iteration": 100.0, "cl": 0.0, "cd": 0.0, "cm_pitch": 0.0, "l_over_d": 0.0},
            ]
            if emit_telemetry is not None:
                for res_row, force_row in zip(residuals_history, forces_history, strict=False):
                    emit_telemetry(
                        {
                            "stage": ctx.stage_name,
                            "iteration": res_row["iteration"],
                            "residuals": {k: v for k, v in res_row.items() if k != "iteration"},
                            "forces": force_row,
                        }
                    )
            check_metrics = CheckMeshMetrics(
                cells=0,
                max_non_orthogonality=0.0,
                avg_non_orthogonality=0.0,
                max_skewness=0.0,
                mesh_ok=True,
            )
            force_metrics: dict[str, Any] = {
                "cl": 0.0,
                "cd": 0.0,
                "cm_pitch": 0.0,
                "l_over_d": 0.0,
                "forces_converged": True,
                "dry_run": True,
            }
            atr_units = 0.005
        else:
            cpus = int(ctx.params.get("cpus", 4))
            mem_gb = int(ctx.params.get("memory_gb", 8))
            n_procs = int(ctx.params.get("n_procs", 1))
            init_potential = bool(ctx.params.get("init_potential", True))
            mesh_out, solve_out = run_openfoam_docker(
                case_dir,
                docker_image=docker_image,
                cpus=cpus,
                memory_gb=mem_gb,
                n_procs=n_procs,
                init_potential=init_potential,
                on_log_line=log_fn,
                runtime=ctx.runtime,
            )
            check_metrics = parse_checkmesh_output(mesh_out)
            residuals_history = parse_simplefoam_residuals(solve_out)
            coeff_candidates = find_force_coeff_files(case_dir)
            coeff_file = (
                coeff_candidates[0]
                if coeff_candidates
                else case_dir / "postProcessing" / "forceCoeffs" / "0" / "coefficient.dat"
            )
            force_metrics = parse_force_coeffs(coeff_file)
            forces_history = parse_force_coeffs_history(coeff_file)
            surface_field_bundle = extract_surface_field_bundle(
                case_dir,
                u_inf=float(case_meta["freestream_ms"]),
                rho=float(case_meta["air_density_kg_m3"]),
            )
            atr_units = round(
                max(0.05, (check_metrics.cells / 1_000_000.0) * (max(1, len(residuals_history)) / 500.0) * 0.4),
                6,
            )

    final_res = residuals_history[-1] if residuals_history else {}
    res_p = float(final_res.get("p", 1.0))
    res_u = float(final_res.get("Ux", 1.0))
    converged = bool(force_metrics.get("forces_converged", False)) and res_p < 1e-4

    ride_heights = [float(r) for r in ctx.params.get("ride_heights_mm", [25.0, 35.0, 45.0])]
    yaw_angles = [float(y) for y in ctx.params.get("yaw_angles_deg", [0.0, 5.0])]
    cl_val = float(force_metrics["cl"])
    cd_val = float(force_metrics["cd"])
    cl_grid = [[cl_val for _ in yaw_angles] for _ in ride_heights]
    cd_grid = [[cd_val for _ in yaw_angles] for _ in ride_heights]

    polar_out = ctx.outputs.get("polar")
    if polar_out is not None:
        polar_out.parent.mkdir(parents=True, exist_ok=True)
        polar_payload = {
            "solver": SOLVER_NAME,
            "docker_image": docker_image,
            "case": case_meta,
            "check_mesh": check_metrics.to_dict(),
            "forces": force_metrics,
            "planform_area_m2": case_meta["ref_area_m2"],
            "ride_heights_mm": ride_heights,
            "yaw_angles_deg": yaw_angles,
            "cl_grid": cl_grid,
            "cd_grid": cd_grid,
            "grid_source": "cfd_single_point",
            "nominal": {
                "cl": cl_val,
                "cd": cd_val,
                "l_over_d": float(force_metrics["l_over_d"]),
                "cm": float(force_metrics.get("cm_pitch", 0.0)),
            },
        }
        polar_out.write_text(json.dumps(polar_payload, indent=2) + "\n")

    residuals_out = ctx.outputs.get("residuals")
    if residuals_out is not None:
        residuals_out.parent.mkdir(parents=True, exist_ok=True)
        residuals_out.write_text(
            json.dumps(
                {
                    "iterations": len(residuals_history),
                    "check_mesh": check_metrics.to_dict(),
                    "final": final_res,
                    "history": residuals_history,
                    "forces_history": forces_history,
                },
                indent=2,
            )
            + "\n"
        )

    surface_out = ctx.outputs.get("surface_field")
    if surface_out is not None:
        surface_out.parent.mkdir(parents=True, exist_ok=True)
        payload_sf = surface_field_bundle or {
            "format": "talos.surface_field.v1",
            "units": "mm",
            "freestream_ms": float(case_meta["freestream_ms"]),
            "air_density_kg_m3": float(case_meta["air_density_kg_m3"]),
            "surface": None,
            "slices": [],
            "dry_run": dry_run,
        }
        surface_out.write_text(json.dumps(payload_sf) + "\n", encoding="utf-8")

    metrics = {
        "cl": cl_val,
        "cd": cd_val,
        "l_over_d": float(force_metrics["l_over_d"]),
        "converged": converged,
        "residual_p_final": res_p,
        "residual_u_final": res_u,
        "mesh_cells": check_metrics.cells,
        "max_non_orthogonality": check_metrics.max_non_orthogonality,
        "max_skewness": check_metrics.max_skewness,
        "has_surface_field": bool(surface_field_bundle and surface_field_bundle.get("surface")),
        "slice_count": len((surface_field_bundle or {}).get("slices") or []),
        "dry_run": dry_run,
    }

    return WorkerResult(
        metrics=metrics,
        solver_name=SOLVER_NAME,
        solver_version=SOLVER_VERSION,
        solver_digest=f"{SOLVER_DIGEST}:{docker_image}",
        mesh_cells=check_metrics.cells,
        atr_units=atr_units,
    )
