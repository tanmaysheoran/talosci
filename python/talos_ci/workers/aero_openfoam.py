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
from collections.abc import Callable
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from talos_ci.workers import WorkerContext, WorkerResult
from talos_ci.workers.docker_runner import run_container

from .openfoam_geometry import (  # noqa: F401
    MESH_PRESETS,
    _find_safe_location_in_mesh,
    _prepare_surface_stl_meters,
    _scale_to_meters,
)
from .openfoam_metrics import (  # noqa: F401
    _RE_RESIDUAL,
    _RE_TIME,
    CheckMeshMetrics,
    _parse_coeff_header,
    parse_checkmesh_output,
    parse_force_coeffs,
    parse_simplefoam_residuals,
)
from .openfoam_templates import _foam_header, generate_openfoam_case  # noqa: F401

SOLVER_NAME = "openfoam-simplefoam"
SOLVER_VERSION = "v2406"
SOLVER_DIGEST = "openfoam-simplefoam:v2406:komega-sst-v3"
DEFAULT_DOCKER_IMAGE = "opencfd/openfoam-default:2406"

def _build_solve_command(*, n_procs: int = 1, init_potential: bool = True) -> str:
    parts: list[str] = []
    if init_potential:
        parts.append("(potentialFoam -noFunctionObjects || true)")
    if n_procs > 1:
        parts.append("decomposePar -force")
        parts.append(f"mpirun -np {int(n_procs)} simpleFoam -parallel")
        parts.append("reconstructPar -latestTime")
    else:
        parts.append("simpleFoam")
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
