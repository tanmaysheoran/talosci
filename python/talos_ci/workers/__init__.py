"""Worker contracts and discovery for Talos CI pipelines."""

from __future__ import annotations

import importlib
import threading
from collections.abc import Callable
from dataclasses import dataclass, field
from importlib.metadata import entry_points
from pathlib import Path
from typing import Any

from talos_ci._optional import import_component, install_hint, require_extra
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


_MOVED_SPECS = {
    "GEOMETRY": ("talos_motorsport", "aero"),
    "AERO_FAST": ("talos_motorsport", "aero"),
    "AERO_MAP": ("talos_motorsport", "aero"),
    "AERO_OPENFOAM": ("talos_openfoam", "openfoam"),
    "OPENFOAM_CASE": ("talos_openfoam", "openfoam"),
    "LAPSIM": ("talos_lapsim_plugin", "lapsim"),
}
_WORKER_COMPONENTS = {
    "talos.workers.geometry": "aero",
    "neuralfoil_vlm": "aero",
    "talos.workers.aero_fast": "aero",
    "talos.workers.aero_map": "aero",
    "openfoam_simplefoam": "openfoam",
    "talos.workers.aero_openfoam": "openfoam",
    "openfoam_case": "openfoam",
    "talos.workers.openfoam_case": "openfoam",
    "talos.workers.lapsim_rust": "lapsim",
    "talos.workers.lapsim": "lapsim",
}


def __getattr__(name: str) -> Any:
    if name in _MOVED_SPECS:
        return getattr(import_component(*_MOVED_SPECS[name]), name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def get_worker_spec(worker_name: str) -> WorkerSpec:
    workers = entry_points(group="talos_ci.workers")
    matches = workers.select(name=worker_name)
    if not matches:
        if component := _WORKER_COMPONENTS.get(worker_name):
            raise ValueError(
                f"Worker '{worker_name}' needs the '{component}' component.\n"
                + install_hint(component)
            )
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
