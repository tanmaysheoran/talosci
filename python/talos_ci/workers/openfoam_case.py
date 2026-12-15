"""Bring-your-own OpenFOAM case directory worker (`openfoam_case` / `talos.workers.openfoam_case`)."""

from __future__ import annotations

import json
import shutil
import tarfile
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from talos_ci.workers import WorkerContext, WorkerResult
from talos_ci.workers.docker_runner import run_container
from talos_ci.workers.openfoam_common import (
    IncrementalResidualParser,
    extract_surface_field_bundle,
    find_force_coeff_files,
    parse_checkmesh_output,
    parse_control_dict,
    parse_force_coeffs,
    parse_force_coeffs_history,
    parse_latest_force_coeff_row,
    parse_simplefoam_residuals,
    parse_solver_info_residuals,
    parse_u_patches,
    validate_solver_name,
)

SOLVER_NAME = "openfoam-case"
SOLVER_VERSION = "v2406"
SOLVER_DIGEST = "openfoam-case:v2406:v1"
DEFAULT_DOCKER_IMAGE = "opencfd/openfoam-default:2406"


def detect_case_steps(case_dir: Path, *, n_procs: int = 1) -> tuple[list[tuple[str, str]], dict[str, Any]]:
    """Inspect an OpenFOAM case directory and return `(steps, metadata)`.

    Each step is `(step_name, shell_command)`.
    - If `Allrun` exists: runs `bash ./Allrun` (not relying on execute bit).
    - Otherwise builds the detected sequence from `0.orig`, mesh dicts, `decomposeParDict`,
      and the validated `application` from `system/controlDict`.
    """
    control_path = case_dir / "system" / "controlDict"
    if not control_path.is_file():
        raise FileNotFoundError(f"Not a valid OpenFOAM case: missing {control_path}")

    ctrl = parse_control_dict(control_path.read_text(encoding="utf-8", errors="replace"))
    u_file = (
        case_dir / "0" / "U"
        if (case_dir / "0" / "U").is_file()
        else (case_dir / "0.orig" / "U" if (case_dir / "0.orig" / "U").is_file() else None)
    )
    patches = parse_u_patches(u_file.read_text(encoding="utf-8", errors="replace")) if u_file else []

    dicts = {
        name: (case_dir / "system" / name).is_file()
        for name in (
            "blockMeshDict",
            "surfaceFeatureExtractDict",
            "snappyHexMeshDict",
            "decomposeParDict",
            "fvSchemes",
            "fvSolution",
        )
    }
    has_allrun = (case_dir / "Allrun").is_file()
    has_zero_orig = (case_dir / "0.orig").is_dir()

    steps: list[tuple[str, str]] = []
    if has_allrun:
        steps.append(("allrun", "bash ./Allrun"))
    else:
        if has_zero_orig and not (case_dir / "0").is_dir():
            steps.append(("init0", "cp -r 0.orig 0"))
        if dicts["blockMeshDict"]:
            steps.append(("blockMesh", "blockMesh"))
        if dicts["surfaceFeatureExtractDict"]:
            steps.append(("surfaceFeatureExtract", "surfaceFeatureExtract"))
        if dicts["snappyHexMeshDict"]:
            steps.append(("snappyHexMesh", "snappyHexMesh -overwrite"))
        steps.append(("checkMesh", "checkMesh"))

        solver = validate_solver_name(ctrl.get("application"))
        if n_procs > 1 and dicts["decomposeParDict"]:
            steps.append(("decomposePar", "decomposePar -force"))
            steps.append(("solve", f"mpirun -np {int(n_procs)} {solver} -parallel"))
            steps.append(("reconstructPar", "reconstructPar"))
        else:
            steps.append(("solve", solver))

    meta = {
        "solver": ctrl.get("application"),
        "end_time": ctrl.get("end_time"),
        "delta_t": ctrl.get("delta_t"),
        "function_objects": ctrl.get("function_objects", []),
        "patches": patches,
        "dicts": dicts,
        "has_allrun": has_allrun,
        "has_zero_orig": has_zero_orig,
        "steps": [cmd for _, cmd in steps],
    }
    return steps, meta


def _normalize_crlf_scripts(case_dir: Path) -> None:
    """Convert CRLF line endings to LF in shell scripts like Allrun/Allclean."""
    for name in ("Allrun", "Allclean", "Allrun-parallel"):
        p = case_dir / name
        if p.is_file():
            raw = p.read_bytes()
            if b"\r\n" in raw:
                p.write_bytes(raw.replace(b"\r\n", b"\n"))


def run_openfoam_case_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute a user-provided OpenFOAM case directory inside a hardened container."""
    case_in = ctx.inputs.get("case")
    if case_in is None or not case_in.is_dir():
        raise ValueError("openfoam_case stage requires a 'case' directory input")

    docker_image = str(ctx.params.get("docker_image", DEFAULT_DOCKER_IMAGE))
    dry_run = bool(ctx.params.get("dry_run", False))
    cpus = int(ctx.params.get("cpus", 2))
    mem_gb = int(ctx.params.get("memory_gb", 4))
    n_procs = int(ctx.params.get("n_procs", cpus))

    work_dir = ctx.runtime.work_dir if ctx.runtime is not None else None
    if work_dir is not None:
        work_dir.mkdir(parents=True, exist_ok=True)
    log_fn = ctx.runtime.log if ctx.runtime is not None else None
    emit_telemetry = ctx.runtime.emit_telemetry if ctx.runtime is not None else None

    policy = getattr(ctx.runtime, "docker_policy", None) or {}
    allowed_images = policy.get("images")
    max_cpus = policy.get("max_cpus")
    max_memory_gb = policy.get("max_memory_gb")
    max_minutes = policy.get("max_minutes")
    run_id = getattr(ctx.runtime, "run_id", "")
    stage = getattr(ctx.runtime, "stage_name", ctx.stage_name)
    cancel = getattr(ctx.runtime, "cancel", None)

    combined_logs: list[str] = []
    forces: dict[str, Any] | None = None
    forces_history: list[dict[str, float]] = []
    residuals: list[dict[str, float]] = []
    surface_field_bundle: dict[str, Any] | None = None
    cells = 0

    with TemporaryDirectory(prefix="talos-ofcase-", dir=work_dir) as tmp_str:
        work_case = Path(tmp_str) / "case"
        shutil.copytree(case_in, work_case, symlinks=False, ignore=shutil.ignore_patterns(".talos"))
        _normalize_crlf_scripts(work_case)
        steps, case_meta = detect_case_steps(work_case, n_procs=n_procs)

        if log_fn:
            log_fn(f"Detected OpenFOAM case ({case_meta['solver'] or 'Allrun'}): {len(steps)} step(s)")
            for step_name, cmd in steps:
                log_fn(f"  step [{step_name}]: {cmd}")

        if dry_run:
            combined_logs.append("Dry-run mode: validated OpenFOAM case and detected steps.\n")
            for step_name, cmd in steps:
                combined_logs.append(f"[dry-run] {step_name}: {cmd}\n")
            atr_units = 0.005
            converged = True
        else:
            res_parser = IncrementalResidualParser()
            last_force_iter = [-1.0]

            def _on_line(line: str) -> None:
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
                        frow = parse_latest_force_coeff_row(work_case)
                        if frow is not None and frow["iteration"] > last_force_iter[0]:
                            last_force_iter[0] = frow["iteration"]
                            payload["forces"] = frow
                        emit_telemetry(payload)

            def _poll_forces() -> None:
                if emit_telemetry is None:
                    return
                frow = parse_latest_force_coeff_row(work_case)
                if frow is not None and frow["iteration"] > last_force_iter[0]:
                    last_force_iter[0] = frow["iteration"]
                    emit_telemetry(
                        {"stage": stage, "iteration": frow["iteration"], "forces": frow}
                    )

            executor = getattr(ctx.runtime, "executor", "docker") if ctx.runtime is not None else "docker"
            slurm_cfg = getattr(ctx.runtime, "slurm_config", None) if ctx.runtime is not None else None
            for step_name, cmd in steps:
                if log_fn:
                    log_fn(f"=== Running {step_name}: {cmd} ===")
                is_mpi = "mpirun" in cmd or "-parallel" in cmd
                if executor == "slurm":
                    from talos_ci.workers.slurm_runner import run_slurm_step

                    out = run_slurm_step(
                        case_dir=work_case,
                        command=cmd,
                        image=docker_image,
                        run_id=run_id,
                        stage=stage,
                        step=step_name,
                        cpus=cpus,
                        memory_gb=mem_gb,
                        on_log_line=_on_line,
                        cancel=cancel,
                        mpi=is_mpi,
                        periodic_hook=_poll_forces if emit_telemetry is not None else None,
                        slurm_config=slurm_cfg,
                    )
                else:
                    out = run_container(
                        case_dir=work_case,
                        command=cmd,
                        image=docker_image,
                        run_id=run_id,
                        stage=stage,
                        step=step_name,
                        cpus=cpus,
                        memory_gb=mem_gb,
                        allowed_images=allowed_images,
                        max_cpus=max_cpus,
                        max_memory_gb=max_memory_gb,
                        max_minutes=max_minutes,
                        on_log_line=_on_line,
                        cancel=cancel,
                        mpi=is_mpi,
                        periodic_hook=_poll_forces if emit_telemetry is not None else None,
                        periodic_interval_s=1.0,
                    )
                combined_logs.append(f"=== {step_name}: {cmd} ===\n{out}\n")
                cm = parse_checkmesh_output(out)
                if cm.cells > 0:
                    cells = cm.cells

            full_out = "\n".join(combined_logs)
            residuals = parse_solver_info_residuals(work_case) or parse_simplefoam_residuals(full_out)

            coeff_files = find_force_coeff_files(work_case)
            if coeff_files:
                try:
                    forces = parse_force_coeffs(coeff_files[0])
                    forces_history = parse_force_coeffs_history(coeff_files[0])
                except (RuntimeError, ValueError, OSError) as exc:
                    if log_fn:
                        log_fn(f"Warning: could not parse {coeff_files[0].name}: {exc}")

            surface_field_bundle = extract_surface_field_bundle(work_case)

            post_tar_out = ctx.outputs.get("post_processing")
            post_dir = work_case / "postProcessing"
            if post_tar_out is not None and post_dir.is_dir():
                post_tar_out.parent.mkdir(parents=True, exist_ok=True)
                with tarfile.open(post_tar_out, "w:gz") as tf:
                    tf.add(post_dir, arcname="postProcessing")

            atr_units = round(
                max(0.05, (max(cells, 50_000) / 1_000_000.0) * (max(1, len(residuals)) / 500.0) * 0.4),
                6,
            )
            converged = bool(forces.get("forces_converged", True)) if forces else True

    summary_out = ctx.outputs.get("summary")
    if summary_out is not None:
        summary_out.parent.mkdir(parents=True, exist_ok=True)
        summary_payload = {
            "solver": case_meta["solver"],
            "docker_image": docker_image,
            "dry_run": dry_run,
            "case": case_meta,
            "mesh_cells": cells,
            "forces": forces,
            "iterations": len(residuals),
            "converged": converged,
        }
        summary_out.write_text(json.dumps(summary_payload, indent=2) + "\n", encoding="utf-8")

    residuals_out = ctx.outputs.get("residuals")
    if residuals_out is not None:
        residuals_out.parent.mkdir(parents=True, exist_ok=True)
        residuals_out.write_text(
            json.dumps(
                {
                    "iterations": len(residuals),
                    "final": residuals[-1] if residuals else {},
                    "history": residuals,
                    "forces_history": forces_history,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )

    surface_out = ctx.outputs.get("surface_field")
    if surface_out is not None:
        surface_out.parent.mkdir(parents=True, exist_ok=True)
        surface_out.write_text(
            json.dumps(
                surface_field_bundle
                or {
                    "format": "talos.surface_field.v1",
                    "units": "mm",
                    "surface": None,
                    "slices": [],
                    "dry_run": dry_run,
                }
            )
            + "\n",
            encoding="utf-8",
        )

    log_out = ctx.outputs.get("log")
    if log_out is not None:
        log_out.parent.mkdir(parents=True, exist_ok=True)
        log_out.write_text("".join(combined_logs), encoding="utf-8")

    metrics: dict[str, Any] = {
        "converged": converged,
        "mesh_cells": cells,
        "iterations": len(residuals),
        "dry_run": dry_run,
    }
    if forces:
        metrics["cl"] = forces["cl"]
        metrics["cd"] = forces["cd"]
        metrics["l_over_d"] = forces["l_over_d"]

    return WorkerResult(
        metrics=metrics,
        solver_name=SOLVER_NAME,
        solver_version=SOLVER_VERSION,
        solver_digest=f"{SOLVER_DIGEST}:{docker_image}",
        mesh_cells=cells,
        atr_units=atr_units,
    )
