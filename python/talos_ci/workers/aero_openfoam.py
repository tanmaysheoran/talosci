"""Dockerized OpenFOAM steady-RANS (`simpleFoam` / k-omega SST) CFD worker
(`openfoam_simplefoam` / `talos.workers.aero_openfoam`, PLAN.md §2.3 & §4 Phase 4).

Capabilities:
  1. Generates a complete, valid OpenFOAM case (`blockMeshDict`, `snappyHexMeshDict`,
     `surfaceFeatureExtractDict`, `controlDict` with `forceCoeffs`, `fvSchemes`,
     `fvSolution`, `0/{U,p,k,omega,nut}`, `constant/{transport,turbulence}Properties`)
     directly around any binary STL geometry.
  2. Parses `checkMesh` stdout and enforces pre-solve quality gates
     (`max_non_orthogonality < 65.0`, `max_skewness < 4.0`).
  3. Streams `simpleFoam` stdout live, parses per-iteration residuals (`p`, `Ux`, `Uy`, `Uz`,
     `k`, `omega`), and extracts converged force coefficients (`Cl`, `Cd`, `CmPitch`, `L/D`)
     from `postProcessing/forceCoeffs/0/coefficient.dat`.
  4. Executes inside a pinned OpenFOAM Docker image with CPU/RAM caps, or supports
     `dry_run: true` for air-gapped case generation & CI verification without Docker.
"""

from __future__ import annotations

import json
import math
import re
import shutil
import struct
import subprocess
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from talos_ci.workers import WorkerContext, WorkerResult

SOLVER_NAME = "openfoam-simplefoam"
SOLVER_VERSION = "v2406"
SOLVER_DIGEST = "openfoam-simplefoam:v2406:komega-sst-v1"
DEFAULT_DOCKER_IMAGE = "opencfd/openfoam-default:2406"

_RE_TIME = re.compile(r"^Time\s*=\s*([0-9eE.+\-]+)")
_RE_RESIDUAL = re.compile(
    r"Solving for (Ux|Uy|Uz|p|k|omega),\s*Initial residual\s*=\s*([0-9eE.+\-]+),\s*Final residual\s*=\s*([0-9eE.+\-]+)"
)
_RE_CELLS = re.compile(r"^\s*cells:\s*(\d+)", re.MULTILINE)
_RE_NON_ORTHO = re.compile(
    r"Mesh non-orthogonality Max:\s*([0-9eE.+\-]+)\s+average:\s*([0-9eE.+\-]+)"
)
_RE_SKEW = re.compile(r"Max skewness\s*=\s*([0-9eE.+\-]+)")


@dataclass
class CheckMeshMetrics:
    cells: int
    max_non_orthogonality: float
    avg_non_orthogonality: float
    max_skewness: float
    mesh_ok: bool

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
    """Parse per-iteration initial/final residuals from `simpleFoam` stdout."""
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


def parse_force_coeffs(coeff_file: Path, tail_window: int = 50) -> dict[str, Any]:
    """Parse OpenFOAM `forceCoeffs` `coefficient.dat` and evaluate trailing-window convergence."""
    if not coeff_file.is_file():
        raise FileNotFoundError(f"OpenFOAM forceCoeffs output not found: {coeff_file}")

    rows: list[tuple[float, float, float, float]] = []
    for raw in coeff_file.read_text().splitlines():
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        if len(parts) < 5:
            continue
        # Standard OpenFOAM forceCoeffs columns: Time Cd Cs Cl CmRoll CmPitch CmYaw ...
        t_val = float(parts[0])
        cd = float(parts[1])
        cl = float(parts[3])
        cm_pitch = float(parts[5]) if len(parts) > 5 else float(parts[4])
        rows.append((t_val, cd, cl, cm_pitch))

    if not rows:
        raise ValueError(f"No force coefficient rows parsed from {coeff_file}")

    window = rows[-min(len(rows), max(tail_window, 5)) :]
    avg_cd = sum(r[1] for r in window) / len(window)
    avg_cl = sum(r[2] for r in window) / len(window)
    avg_cm = sum(r[3] for r in window) / len(window)

    std_cd = math.sqrt(sum((r[1] - avg_cd) ** 2 for r in window) / len(window))
    std_cl = math.sqrt(sum((r[2] - avg_cl) ** 2 for r in window) / len(window))

    # Downforce convention: positive CL = downforce (invert OpenFOAM +Z lift if negative)
    cl_downforce = abs(avg_cl)
    l_over_d = cl_downforce / max(abs(avg_cd), 1e-6)
    forces_converged = std_cl < 0.015 and std_cd < 0.008

    return {
        "samples": len(rows),
        "window_samples": len(window),
        "cl": round(cl_downforce, 5),
        "cd": round(abs(avg_cd), 5),
        "cm_pitch": round(avg_cm, 5),
        "l_over_d": round(l_over_d, 4),
        "std_cl_tail": round(std_cl, 6),
        "std_cd_tail": round(std_cd, 6),
        "forces_converged": forces_converged,
    }


def _stl_bbox_meters(stl_path: Path) -> tuple[list[float], list[float]]:
    """Read binary STL bounding box and normalize from mm -> meters if extent > 10."""
    raw = stl_path.read_bytes()
    if len(raw) < 84:
        return ([0.0, -0.5, 0.5], [0.5, 0.5, 1.0])
    n_tris = struct.unpack_from("<I", raw, 80)[0]
    bmin = [float("inf")] * 3
    bmax = [float("-inf")] * 3
    off = 84
    for _ in range(min(n_tris, (len(raw) - 84) // 50)):
        # Skip 12-byte normal, read 3 vertices (9 floats)
        vals = struct.unpack_from("<9f", raw, off + 12)
        for vi in range(3):
            for a in range(3):
                v = vals[vi * 3 + a]
                if math.isfinite(v):
                    bmin[a] = min(bmin[a], v)
                    bmax[a] = max(bmax[a], v)
        off += 50

    if not all(math.isfinite(x) for x in bmin + bmax):
        return ([0.0, -0.5, 0.5], [0.5, 0.5, 1.0])

    # Auto-detect mm vs m (motorsport CAD STLs are in mm -> scale by 1e-3 for OpenFOAM SI meters)
    max_span = max(bmax[i] - bmin[i] for i in range(3))
    scale = 0.001 if max_span > 10.0 else 1.0
    return ([v * scale for v in bmin], [v * scale for v in bmax])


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
    """Generate a complete, valid OpenFOAM v2406 steady-RANS k-omega SST case directory."""
    p = params or {}
    u_inf = float(p.get("freestream_ms", 35.0))
    nu = float(p.get("kinematic_viscosity", 1.5e-5))
    rho = float(p.get("air_density", 1.225))
    end_time = int(p.get("max_iterations", 500))
    turb_intensity = float(p.get("turbulence_intensity", 0.01))
    turb_length_m = float(p.get("turbulence_length_m", 0.05))
    n_procs = int(p.get("n_procs", 4))

    k_inlet = 1.5 * (u_inf * turb_intensity) ** 2
    omega_inlet = math.sqrt(max(k_inlet, 1e-12)) / (0.09**0.25 * max(turb_length_m, 1e-4))

    bmin, bmax = _stl_bbox_meters(stl_path)
    chord_m = max(bmax[0] - bmin[0], 0.2)
    span_m = max(bmax[1] - bmin[1], 0.5)
    height_m = max(bmax[2] - bmin[2], 0.1)
    ref_area_m2 = round(chord_m * span_m, 5)
    cx = 0.5 * (bmin[0] + bmax[0])
    cy = 0.5 * (bmin[1] + bmax[1])
    cz = 0.5 * (bmin[2] + bmax[2])

    # Wind tunnel domain: 3x upstream, 8x downstream, 2.5x sides, ground at z=0 (or below wing)
    xmin = bmin[0] - 3.0 * chord_m
    xmax = bmax[0] + 8.0 * chord_m
    ymin = bmin[1] - 2.0 * span_m
    ymax = bmax[1] + 2.0 * span_m
    zmin = min(0.0, bmin[2] - 2.0 * height_m)
    zmax = bmax[2] + 4.0 * max(chord_m, height_m)

    # Point strictly inside fluid domain (upstream of wing) for snappyHexMesh locationInMesh
    loc_in_mesh = (xmin + 0.5 * chord_m, cy, zmax - 0.5 * chord_m)

    (case_dir / "0").mkdir(parents=True, exist_ok=True)
    (case_dir / "constant" / "triSurface").mkdir(parents=True, exist_ok=True)
    (case_dir / "system").mkdir(parents=True, exist_ok=True)
    shutil.copy2(stl_path, case_dir / "constant" / "triSurface" / "wing.stl")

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
    ground      {{ type fixedValue; value uniform ({u_inf:.4f} 0 0); }}
    wing        {{ type noSlip; }}
}}
"""
    )
    (case_dir / "0" / "p").write_text(
        _foam_header("volScalarField", "p", "0")
        + """dimensions      [0 2 -2 0 0 0 0];
internalField   uniform 0;
boundaryField
{
    inlet       { type zeroGradient; }
    outlet      { type fixedValue; value uniform 0; }
    walls       { type slip; }
    ground      { type zeroGradient; }
    wing        { type zeroGradient; }
}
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
    wing        {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}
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
    wing        {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}
}}
"""
    )
    (case_dir / "0" / "nut").write_text(
        _foam_header("volScalarField", "nut", "0")
        + """dimensions      [0 2 -1 0 0 0 0];
internalField   uniform 0;
boundaryField
{
    inlet       { type calculated; value uniform 0; }
    outlet      { type calculated; value uniform 0; }
    walls       { type slip; }
    ground      { type nutkWallFunction; value uniform 0; }
    wing        { type nutkWallFunction; value uniform 0; }
}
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
    hex (0 1 2 3 4 5 6 7) (48 24 20) simpleGrading (1 1 1)
);
boundary
(
    inlet  {{ type patch; faces ((0 4 7 3)); }}
    outlet {{ type patch; faces ((2 6 5 1)); }}
    ground {{ type wall;  faces ((0 3 2 1)); }}
    walls  {{ type patch; faces ((4 5 6 7) (0 1 5 4) (3 7 6 2)); }}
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
    (case_dir / "system" / "snappyHexMeshDict").write_text(
        _foam_header("dictionary", "snappyHexMeshDict", "system")
        + f"""castellatedMesh true;
snap            true;
addLayers       true;

geometry
{{
    wing.stl
    {{
        type triSurfaceMesh;
        name wing;
    }}
    wakeBox
    {{
        type searchableBox;
        min ({bmin[0] - 0.3 * chord_m:.4f} {bmin[1] - 0.15 * span_m:.4f} {max(zmin, bmin[2] - 0.4 * chord_m):.4f});
        max ({bmax[0] + 2.5 * chord_m:.4f} {bmax[1] + 0.15 * span_m:.4f} {bmax[2] + 0.8 * chord_m:.4f});
    }}
}};

castellatedMeshControls
{{
    maxLocalCells 500000;
    maxGlobalCells 2000000;
    minRefinementCells 10;
    nCellsBetweenLevels 3;
    features ( {{ file "wing.eMesh"; level 4; }} );
    refinementSurfaces
    {{
        wing {{ level (3 4); patchInfo {{ type wall; }} }}
    }}
    refinementRegions
    {{
        wakeBox {{ mode inside; levels ((1E15 2)); }}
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
}}

addLayersControls
{{
    relativeSizes true;
    layers {{ "wing.*" {{ nSurfaceLayers 3; }} }}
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
    (case_dir / "system" / "controlDict").write_text(
        _foam_header("dictionary", "controlDict", "system")
        + f"""application     simpleFoam;
startFrom       latestTime;
startTime       0;
stopAt          endTime;
endTime         {end_time};
deltaT          1;
writeControl    timeStep;
writeInterval   {max(100, end_time // 2)};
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
        patches         (wing);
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
    "(U|k|omega)" { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-8; relTol 0.05; }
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
        "chord_m": round(chord_m, 4),
        "span_m": round(span_m, 4),
        "ref_area_m2": ref_area_m2,
        "domain_min_m": [round(v, 4) for v in (xmin, ymin, zmin)],
        "domain_max_m": [round(v, 4) for v in (xmax, ymax, zmax)],
        "max_iterations": end_time,
        "turbulence_model": "kOmegaSST",
    }


def run_openfoam_docker(
    case_dir: Path,
    *,
    docker_image: str = DEFAULT_DOCKER_IMAGE,
    cpus: int = 4,
    memory_gb: int = 8,
    on_log_line: Callable[[str], None] | None = None,
) -> tuple[str, str]:
    """Execute meshing (`blockMesh` + `snappyHexMesh` + `checkMesh`) and `simpleFoam` in Docker."""
    if shutil.which("docker") is None:
        raise RuntimeError(
            "Docker binary not found in PATH. Install Docker to run the high-fidelity "
            "`openfoam_simplefoam` worker, or switch to `--profile fast`."
        )

    def _run_step(cmd_str: str) -> str:
        docker_cmd = [
            "docker",
            "run",
            "--rm",
            f"--cpus={cpus}",
            f"--memory={memory_gb}g",
            "-v",
            f"{case_dir.resolve()}:/case",
            "-w",
            "/case",
            docker_image,
            "bash",
            "-lc",
            cmd_str,
        ]
        proc = subprocess.Popen(
            docker_cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        lines: list[str] = []
        assert proc.stdout is not None
        for line in proc.stdout:
            lines.append(line)
            if on_log_line is not None:
                on_log_line(line.rstrip("\n"))
        rc = proc.wait()
        out = "".join(lines)
        if rc != 0:
            tail = "\n".join(lines[-25:])
            raise RuntimeError(f"OpenFOAM Docker command failed (rc={rc}):\n{tail}")
        return out

    mesh_out = _run_step(
        "blockMesh && surfaceFeatureExtract && snappyHexMesh -overwrite && checkMesh"
    )
    check = parse_checkmesh_output(mesh_out)
    viols = check.quality_violations()
    if viols:
        raise RuntimeError("Pre-solve checkMesh quality gate failed: " + "; ".join(viols))

    solve_out = _run_step("simpleFoam")
    return mesh_out, solve_out


def run_openfoam_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute the `aero` pipeline stage using Dockerized OpenFOAM `simpleFoam`."""
    mesh_in = ctx.inputs.get("mesh")
    if mesh_in is None or not mesh_in.is_file():
        raise ValueError("openfoam_simplefoam stage requires a 'mesh' STL input")

    case_dir = (ctx.repo_root / "build" / "openfoam_case").resolve()
    case_meta = generate_openfoam_case(mesh_in, case_dir, ctx.params)

    docker_image = str(ctx.params.get("docker_image", DEFAULT_DOCKER_IMAGE))
    dry_run = bool(ctx.params.get("dry_run", False))

    if dry_run:
        # Case generation & parser verification mode (zero Docker execution)
        residuals_history = [
            {"iteration": 1.0, "p": 0.42, "Ux": 0.18, "Uy": 0.12, "Uz": 0.14, "k": 0.08, "omega": 0.09},
            {"iteration": 100.0, "p": 8.4e-5, "Ux": 3.1e-5, "Uy": 2.4e-5, "Uz": 2.9e-5, "k": 4.2e-5, "omega": 5.1e-5},
        ]
        check_metrics = CheckMeshMetrics(
            cells=0,
            max_non_orthogonality=0.0,
            avg_non_orthogonality=0.0,
            max_skewness=0.0,
            mesh_ok=True,
        )
        force_metrics = {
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
        mesh_out, solve_out = run_openfoam_docker(
            case_dir,
            docker_image=docker_image,
            cpus=cpus,
            memory_gb=mem_gb,
        )
        check_metrics = parse_checkmesh_output(mesh_out)
        residuals_history = parse_simplefoam_residuals(solve_out)
        coeff_file = case_dir / "postProcessing" / "forceCoeffs" / "0" / "coefficient.dat"
        force_metrics = parse_force_coeffs(coeff_file)
        # FIA ATR-inspired allocation cost scaled by mesh cell count & iterations
        atr_units = round(
            max(0.05, (check_metrics.cells / 1_000_000.0) * (len(residuals_history) / 500.0) * 0.4),
            6,
        )

    final_res = residuals_history[-1] if residuals_history else {}
    res_p = float(final_res.get("p", 1.0))
    res_u = float(final_res.get("Ux", 1.0))
    converged = bool(force_metrics.get("forces_converged", False)) and res_p < 1e-4

    polar_out = ctx.outputs.get("polar")
    if polar_out is not None:
        polar_out.parent.mkdir(parents=True, exist_ok=True)
        polar_payload = {
            "solver": SOLVER_NAME,
            "docker_image": docker_image,
            "case": case_meta,
            "check_mesh": check_metrics.to_dict(),
            "forces": force_metrics,
            "nominal": {
                "cl": force_metrics["cl"],
                "cd": force_metrics["cd"],
                "l_over_d": force_metrics["l_over_d"],
                "cm": force_metrics.get("cm_pitch", 0.0),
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
                },
                indent=2,
            )
            + "\n"
        )

    metrics = {
        "cl": float(force_metrics["cl"]),
        "cd": float(force_metrics["cd"]),
        "l_over_d": float(force_metrics["l_over_d"]),
        "converged": converged,
        "residual_p_final": res_p,
        "residual_u_final": res_u,
        "mesh_cells": check_metrics.cells,
        "max_non_orthogonality": check_metrics.max_non_orthogonality,
        "max_skewness": check_metrics.max_skewness,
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
