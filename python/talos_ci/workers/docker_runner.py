"""Hardened Docker container runner for opt-in CFD workers with sentinel check, allowlist, and kill-on-cancel."""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import threading
import time
from collections.abc import Callable
from pathlib import Path
from typing import TYPE_CHECKING, Any
from uuid import uuid4

from talos_ci.workers import RunCancelledError

if TYPE_CHECKING:
    from talos_ci.server.settings import ServerSettings

DEFAULT_DOCKER_IMAGES = ("opencfd/openfoam-default:2406",)
SENTINEL_NAME = ".talos-mount-sentinel"
MOUNT_MISSING_RC = 86
_SAFE_LABEL = re.compile(r"[^a-zA-Z0-9_.-]+")


def probe_docker(settings: ServerSettings) -> dict[str, Any]:
    """Probe local Docker availability when `--allow-docker-workers` is enabled."""
    images = list(settings.docker_images)
    default_image = images[0] if images else DEFAULT_DOCKER_IMAGES[0]
    base = {
        "enabled": bool(settings.allow_docker_workers),
        "available": False,
        "images": images,
        "default_image": default_image,
        "max_cpus": int(settings.docker_max_cpus),
        "max_memory_gb": int(settings.docker_max_memory_gb),
        "max_minutes": int(settings.docker_max_minutes),
    }
    if not settings.allow_docker_workers:
        base["reason"] = "Docker CFD workers are disabled (start server with --allow-docker-workers)."
        return base
    if shutil.which("docker") is None:
        base["reason"] = "Docker CLI was not found on PATH."
        return base
    try:
        proc = subprocess.run(
            ["docker", "info", "--format", "{{.ServerVersion}}"],
            capture_output=True,
            text=True,
            timeout=5,
            check=False,
        )
        if proc.returncode == 0:
            base["available"] = True
            base["server_version"] = proc.stdout.strip()
            return base
        err = (proc.stderr or proc.stdout or "").strip()
        base["reason"] = err or f"docker info exited with status {proc.returncode}."
        return base
    except (OSError, subprocess.SubprocessError) as exc:
        base["reason"] = str(exc)
        return base


def cleanup_orphaned_containers() -> int:
    """Remove any leftover containers carrying `talos.managed=true` from a prior crash."""
    if shutil.which("docker") is None:
        return 0
    try:
        listed = subprocess.run(
            ["docker", "ps", "-aq", "--filter", "label=talos.managed=true"],
            capture_output=True,
            text=True,
            timeout=10,
            check=False,
        )
        ids = [line.strip() for line in listed.stdout.splitlines() if line.strip()]
        if not ids:
            return 0
        subprocess.run(
            ["docker", "rm", "-f", *ids],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
        return len(ids)
    except (OSError, subprocess.SubprocessError):
        return 0


def _sanitize_name(value: str, fallback: str) -> str:
    cleaned = _SAFE_LABEL.sub("-", value).strip("-")
    return cleaned[:24] if cleaned else fallback


def run_container(
    *,
    case_dir: Path,
    command: str,
    image: str,
    run_id: str = "",
    stage: str = "aero",
    step: str = "run",
    cpus: int = 2,
    memory_gb: int = 4,
    timeout_seconds: int = 3600,
    allowed_images: tuple[str, ...] | list[str] | None = None,
    max_cpus: int | None = None,
    max_memory_gb: int | None = None,
    max_minutes: int | None = None,
    on_log_line: Callable[[str], None] | None = None,
    cancel: threading.Event | None = None,
    extra_env: dict[str, str] | None = None,
    mpi: bool = False,
    shm_size_mb: int | None = None,
    periodic_hook: Callable[[], None] | None = None,
    periodic_interval_s: float = 1.0,
) -> str:
    """Run a hardened, named, labelled OpenFOAM container mounted on `case_dir`."""
    if shutil.which("docker") is None:
        raise RuntimeError(
            "Docker binary not found in PATH. Install Docker to run CFD workers, or use dry_run."
        )

    if allowed_images is not None and image not in allowed_images:
        raise ValueError(
            f"Docker image {image!r} is not in the server allowlist: {list(allowed_images)}"
        )

    eff_cpus = max(1, int(cpus))
    if max_cpus is not None:
        eff_cpus = min(eff_cpus, max(1, int(max_cpus)))
    eff_mem = max(1, int(memory_gb))
    if max_memory_gb is not None:
        eff_mem = min(eff_mem, max(1, int(max_memory_gb)))
    eff_timeout = max(10, int(timeout_seconds))
    if max_minutes is not None:
        eff_timeout = min(eff_timeout, max(1, int(max_minutes)) * 60)

    resolved_case = case_dir.resolve()
    sentinel = resolved_case / SENTINEL_NAME
    sentinel_token = uuid4().hex
    sentinel.write_text(sentinel_token, encoding="utf-8")

    rid = _sanitize_name(run_id[:12] if run_id else uuid4().hex[:12], "run")
    st = _sanitize_name(stage, "stage")
    sp = _sanitize_name(step, "step")
    container_name = f"talos-{rid}-{st}-{sp}"

    wrapped_cmd = (
        f'if [ ! -f "/case/{SENTINEL_NAME}" ]; then '
        f'echo "TALOS_MOUNT_MISSING" >&2; exit {MOUNT_MISSING_RC}; '
        f"fi; cd /case && {command}"
    )

    uid = os.getuid() if hasattr(os, "getuid") else 1000
    gid = os.getgid() if hasattr(os, "getgid") else 1000

    docker_cmd = [
        "docker",
        "run",
        "--rm",
        "--init",
        "--name",
        container_name,
        "--label",
        "talos.managed=true",
        "--label",
        f"talos.run_id={rid}",
        "--label",
        f"talos.stage={st}",
        "--network",
        "none",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        "512",
        "--user",
        f"{uid}:{gid}",
        "-e",
        "HOME=/tmp",
        f"--cpus={eff_cpus}",
        f"--memory={eff_mem}g",
        "-v",
        f"{resolved_case}:/case",
        "-w",
        "/case",
    ]
    eff_shm = shm_size_mb if shm_size_mb is not None else (512 if mpi else None)
    if eff_shm is not None and eff_shm > 0:
        docker_cmd.append(f"--shm-size={int(eff_shm)}m")
    merged_env: dict[str, str] = {}
    if mpi:
        merged_env["OMPI_MCA_btl_vader_single_copy_mechanism"] = "none"
        merged_env["OMPI_MCA_rmaps_base_oversubscribe"] = "1"
        merged_env["OMPI_MCA_btl"] = "self,vader"
    if extra_env:
        merged_env.update(extra_env)
    for k, v in merged_env.items():
        docker_cmd.extend(["-e", f"{k}={v}"])
    docker_cmd.extend([image, "bash", "-lc", wrapped_cmd])

    try:
        if cancel is not None and cancel.is_set():
            raise RunCancelledError("Run cancelled before starting Docker container.")

        proc = subprocess.Popen(
            docker_cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )

        stop_watch = threading.Event()
        killed_reason: list[str] = []

        def _kill_container(reason: str) -> None:
            if not killed_reason:
                killed_reason.append(reason)
            try:
                subprocess.run(
                    ["docker", "kill", container_name],
                    capture_output=True,
                    timeout=10,
                    check=False,
                )
            except (OSError, subprocess.SubprocessError):
                pass
            try:
                proc.terminate()
            except OSError:
                pass

        def _watchdog() -> None:
            deadline = time.monotonic() + eff_timeout
            last_hook = time.monotonic()
            while not stop_watch.wait(timeout=0.25):
                if cancel is not None and cancel.is_set():
                    _kill_container("cancelled")
                    return
                now = time.monotonic()
                if now >= deadline:
                    _kill_container("timeout")
                    return
                if periodic_hook is not None and (now - last_hook) >= max(0.25, periodic_interval_s):
                    last_hook = now
                    try:
                        periodic_hook()
                    except (OSError, ValueError, RuntimeError):
                        pass

        watcher = threading.Thread(target=_watchdog, daemon=True)
        watcher.start()

        lines: list[str] = []
        assert proc.stdout is not None
        try:
            for line in proc.stdout:
                lines.append(line)
                if on_log_line is not None:
                    on_log_line(line.rstrip("\r\n"))
        finally:
            stop_watch.set()
            rc = proc.wait()
            watcher.join(timeout=2.0)

        out = "".join(lines)
        if killed_reason:
            if killed_reason[0] == "cancelled":
                raise RunCancelledError("Docker CFD container killed due to cancellation.")
            raise TimeoutError(
                f"Docker CFD step '{step}' timed out after {eff_timeout}s."
            )
        if rc == MOUNT_MISSING_RC or "TALOS_MOUNT_MISSING" in out:
            raise RuntimeError(
                f"Docker can't see {resolved_case} — verify the host bind mount path matches inside the container."
            )
        if rc != 0:
            tail = "\n".join(lines[-25:])
            raise RuntimeError(f"OpenFOAM Docker command failed (rc={rc}):\n{tail}")
        return out
    finally:
        sentinel.unlink(missing_ok=True)
