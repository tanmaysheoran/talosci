"""Slurm HPC batch executor for OpenFOAM workers (`--executor slurm`)."""

from __future__ import annotations

import shutil
import subprocess
import threading
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any
from uuid import uuid4

from talos_ci.workers import RunCancelledError


def build_sbatch_script(
    *,
    case_dir: Path,
    command: str,
    image: str,
    job_name: str,
    log_file: Path,
    cpus: int = 4,
    memory_gb: int = 8,
    timeout_minutes: int = 60,
    partition: str | None = None,
    account: str | None = None,
    container_runtime: str = "apptainer",
    mpi: bool = False,
) -> str:
    """Render an sbatch script executing an OpenFOAM step on a Slurm HPC node."""
    hh = timeout_minutes // 60
    mm = timeout_minutes % 60
    headers = [
        "#!/usr/bin/env bash",
        f"#SBATCH --job-name={job_name}",
        f"#SBATCH --cpus-per-task={max(1, int(cpus))}",
        f"#SBATCH --mem={max(1, int(memory_gb))}G",
        f"#SBATCH --time={hh:02d}:{mm:02d}:00",
        f"#SBATCH --output={log_file}",
        f"#SBATCH --error={log_file}",
    ]
    if partition:
        headers.append(f"#SBATCH --partition={partition}")
    if account:
        headers.append(f"#SBATCH --account={account}")

    env_lines = [
        "set -euo pipefail",
        f'cd "{case_dir}"',
    ]
    if mpi:
        env_lines.append("export OMPI_MCA_btl_vader_single_copy_mechanism=none")
        env_lines.append("export OMPI_MCA_rmaps_base_oversubscribe=1")

    if container_runtime in {"apptainer", "singularity"}:
        img_ref = image if ("://" in image or image.endswith(".sif")) else f"docker://{image}"
        exec_line = (
            f'{container_runtime} exec --cleanenv --bind "{case_dir}:/case" --pwd /case '
            f'"{img_ref}" bash -lc {command!r}'
        )
    elif container_runtime == "native":
        exec_line = command
    else:
        exec_line = f'docker run --rm --network none -v "{case_dir}:/case" -w /case "{image}" bash -lc {command!r}'

    return "\n".join([*headers, "", *env_lines, exec_line, ""])


def run_slurm_step(
    *,
    case_dir: Path,
    command: str,
    image: str,
    run_id: str = "",
    stage: str = "aero",
    step: str = "run",
    cpus: int = 4,
    memory_gb: int = 8,
    timeout_seconds: int = 3600,
    on_log_line: Callable[[str], None] | None = None,
    cancel: threading.Event | None = None,
    mpi: bool = False,
    periodic_hook: Callable[[], None] | None = None,
    slurm_config: dict[str, Any] | None = None,
) -> str:
    """Submit an OpenFOAM step via `sbatch`, stream its log live, and cancel via `scancel` if requested."""
    if shutil.which("sbatch") is None:
        raise RuntimeError("Slurm 'sbatch' binary not found on PATH.")

    cfg = slurm_config or {}
    resolved_case = case_dir.resolve()
    job_tag = f"talos-{(run_id or uuid4().hex)[:8]}-{stage}-{step}"[:48]
    script_path = resolved_case / f".talos-slurm-{step}.sh"
    log_path = resolved_case / f".talos-slurm-{step}.out"

    script_text = build_sbatch_script(
        case_dir=resolved_case,
        command=command,
        image=image,
        job_name=job_tag,
        log_file=log_path,
        cpus=cpus,
        memory_gb=memory_gb,
        timeout_minutes=max(1, int(timeout_seconds // 60)),
        partition=cfg.get("partition"),
        account=cfg.get("account"),
        container_runtime=str(cfg.get("container_runtime") or "apptainer"),
        mpi=mpi,
    )
    script_path.write_text(script_text, encoding="utf-8")

    if cancel is not None and cancel.is_set():
        raise RunCancelledError("Run cancelled before Slurm submission.")

    submit = subprocess.run(
        ["sbatch", "--parsable", str(script_path)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    if submit.returncode != 0:
        raise RuntimeError(f"sbatch submission failed (rc={submit.returncode}): {submit.stderr or submit.stdout}")
    slurm_job_id = submit.stdout.strip().split(";")[0].strip()
    if not slurm_job_id:
        raise RuntimeError(f"Could not parse Slurm job ID from sbatch output: {submit.stdout!r}")

    if on_log_line is not None:
        on_log_line(f"Submitted Slurm job {slurm_job_id} ({job_tag})")

    deadline = time.monotonic() + max(10, int(timeout_seconds))
    log_offset = 0
    collected: list[str] = []

    def _drain_log() -> None:
        nonlocal log_offset
        if not log_path.is_file():
            return
        try:
            with log_path.open("r", encoding="utf-8", errors="replace") as fh:
                fh.seek(log_offset)
                chunk = fh.read()
                log_offset = fh.tell()
            if chunk:
                collected.append(chunk)
                if on_log_line is not None:
                    for line in chunk.splitlines():
                        on_log_line(line)
        except OSError:
            pass

    def _cancel_slurm() -> None:
        if shutil.which("scancel"):
            subprocess.run(["scancel", slurm_job_id], capture_output=True, timeout=10, check=False)

    def _is_active() -> bool:
        if shutil.which("squeue") is None:
            return False
        proc = subprocess.run(
            ["squeue", "-h", "-j", slurm_job_id, "-o", "%T"],
            capture_output=True,
            text=True,
            timeout=10,
            check=False,
        )
        state = proc.stdout.strip().upper()
        return bool(state) and state not in {"COMPLETED", "FAILED", "CANCELLED", "TIMEOUT", "NODE_FAIL"}

    def _exit_state() -> tuple[str, int]:
        if shutil.which("sacct") is None:
            return ("COMPLETED", 0)
        proc = subprocess.run(
            ["sacct", "-n", "-P", "-j", slurm_job_id, "--format=State,ExitCode"],
            capture_output=True,
            text=True,
            timeout=10,
            check=False,
        )
        for line in proc.stdout.splitlines():
            parts = [p.strip() for p in line.split("|")]
            if len(parts) >= 2 and parts[0]:
                st = parts[0].split()[0].upper()
                rc_str = parts[1].split(":")[0]
                try:
                    rc = int(rc_str)
                except ValueError:
                    rc = 0 if st == "COMPLETED" else 1
                return (st, rc)
        return ("COMPLETED", 0)

    poll_interval = float(cfg.get("poll_interval_s", 1.0))
    while True:
        _drain_log()
        if periodic_hook is not None:
            try:
                periodic_hook()
            except (OSError, ValueError, RuntimeError):
                pass
        if cancel is not None and cancel.is_set():
            _cancel_slurm()
            raise RunCancelledError(f"Slurm job {slurm_job_id} cancelled.")
        if time.monotonic() >= deadline:
            _cancel_slurm()
            raise TimeoutError(f"Slurm job {slurm_job_id} timed out after {timeout_seconds}s.")
        if not _is_active():
            break
        time.sleep(max(0.05, poll_interval))

    _drain_log()
    state, rc = _exit_state()
    out = "".join(collected)
    if state != "COMPLETED" or rc != 0:
        tail = "\n".join(out.splitlines()[-25:])
        raise RuntimeError(f"Slurm job {slurm_job_id} ended with state={state} rc={rc}:\n{tail}")
    return out
