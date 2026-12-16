"""Motorsport physics & geometry workers for Talos CI pipelines."""

from __future__ import annotations

import importlib
import threading
from collections.abc import Callable
from dataclasses import dataclass, field
from importlib.metadata import entry_points
from pathlib import Path
from typing import Any

from talos_ci._optional import require_extra
from talos_ci.vcs import TalosRepository


class RunCancelledError(RuntimeError):
    """Raised when a running pipeline or worker is cancelled."""


@dataclass
class WorkerRuntime:
    """Optional live runtime services injected by the server/runner."""

    run_id: str = ""
    log: Callable[[str], None] = lambda _line: None
    emit_telemetry: Callable[[dict[str, Any]], None] = lambda _payload: None
    cancel: threading.Event = field(default_factory=threading.Event)
    work_dir: Path | None = None
    docker_policy: Any = None
    stage_name: str = ""
    executor: str = "docker"
    slurm_config: dict[str, Any] | None = None


@dataclass
class WorkerContext:
    """Execution context passed to every pipeline stage worker."""

    repo: TalosRepository
    repo_root: Path
    stage_name: str
    profile: str
    regulation_profile: str
    inputs: dict[str, Path]
    input_artifact_ids: dict[str, str]
    outputs: dict[str, Path]
    params: dict[str, Any]
    runtime: WorkerRuntime | None = None


@dataclass
class WorkerResult:
    """Structured output returned by a stage worker."""

    metrics: dict[str, Any]
    solver_name: str
    solver_version: str
    solver_digest: str
    mesh_cells: int = 0
    atr_units: float = 0.0
    extra_compute: dict[str, Any] = field(default_factory=dict)


WorkerFn = Callable[[WorkerContext], WorkerResult]

@dataclass(frozen=True)
class WorkerSpec:
    target: str
    digest: str
    hosted: bool = True
    extra: str | None = None

    def load(self) -> WorkerFn:
        if self.extra is not None:
            require_extra(self.extra)
        module, name = self.target.split(":", 1)
        return getattr(importlib.import_module(module), name)


GEOMETRY = WorkerSpec(
    "talos_ci.workers.geometry:run_geometry_worker",
    "talos-geometry:v0.1.0:naca4-endplate-canon",
    extra="ci",
)
AERO_FAST = WorkerSpec(
    "talos_ci.workers.aero_fast:run_aero_fast_worker",
    "neuralfoil_vlm:v0.3.3:prandtl-hoerner-slot-ge-v1",
    extra="aero",
)
AERO_OPENFOAM = WorkerSpec(
    "talos_ci.workers.aero_openfoam:run_openfoam_worker",
    "openfoam-simplefoam:v2406:komega-sst-v3",
    hosted=False,
    extra="ci",
)
OPENFOAM_CASE = WorkerSpec(
    "talos_ci.workers.openfoam_case:run_openfoam_case_worker",
    "openfoam-case:v2406:v1",
    hosted=False,
    extra="ci",
)
AERO_MAP = WorkerSpec(
    "talos_ci.workers.aero_map:run_aero_map_worker",
    "talos-aero-map:v0.1.0:full-car-balance",
    extra="ci",
)
LAPSIM = WorkerSpec(
    "talos_ci.workers.lapsim:run_lapsim_worker",
    "talos-lapsim-rust:v0.1.0:qss-ggv-rk2",
    extra="lapsim",
)


def get_worker_spec(worker_name: str) -> WorkerSpec:
    workers = entry_points(group="talos_ci.workers")
    matches = workers.select(name=worker_name)
    if not matches:
        available = sorted(worker.name for worker in workers)
        raise ValueError(f"Unknown worker '{worker_name}'. Available workers: {available}")
    if len(matches) > 1:
        raise ValueError(f"Multiple workers registered with name '{worker_name}'.")
    spec = next(iter(matches)).load()
    if not isinstance(spec, WorkerSpec):
        raise TypeError(f"'{worker_name}' must declare a WorkerSpec.")
    return spec


def get_worker_digest(worker_name: str) -> str:
    """Return pinned solver digest without importing worker dependencies."""
    return get_worker_spec(worker_name).digest


def load_worker_fn(worker_name: str) -> WorkerFn:
    """Lazily import and return the stage worker callable (only invoked on cache miss)."""
    return get_worker_spec(worker_name).load()


def resolve_worker(worker_name: str) -> tuple[WorkerFn, str]:
    """Resolve a declarative worker string from `talos.yaml` to `(fn, solver_digest)`."""
    return load_worker_fn(worker_name), get_worker_digest(worker_name)


__all__ = [
    "RunCancelledError",
    "WorkerContext",
    "WorkerFn",
    "WorkerResult",
    "WorkerRuntime",
    "WorkerSpec",
    "get_worker_digest",
    "load_worker_fn",
    "resolve_worker",
]
