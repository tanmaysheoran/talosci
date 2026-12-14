"""Motorsport physics & geometry workers for Talos CI pipelines."""

from __future__ import annotations

import importlib
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from talos_ci.vcs import TalosRepository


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

# Lightweight registry mapping worker name -> (module, callable_name, pinned solver_digest).
# Keeping solver_digest here allows 0 ms cache hits without importing heavy scientific modules!
_WORKER_REGISTRY: dict[str, tuple[str, str, str]] = {
    "talos.workers.geometry": (
        "talos_ci.workers.geometry",
        "run_geometry_worker",
        "talos-geometry:v0.1.0:naca4-endplate-canon",
    ),
    "neuralfoil_vlm": (
        "talos_ci.workers.aero_fast",
        "run_aero_fast_worker",
        "neuralfoil_vlm:v0.3.3:prandtl-hoerner-slot-ge-v1",
    ),
    "talos.workers.aero_fast": (
        "talos_ci.workers.aero_fast",
        "run_aero_fast_worker",
        "neuralfoil_vlm:v0.3.3:prandtl-hoerner-slot-ge-v1",
    ),
    "openfoam_simplefoam": (
        "talos_ci.workers.aero_openfoam",
        "run_openfoam_worker",
        "openfoam-simplefoam:v2406:komega-sst-v1",
    ),
    "talos.workers.aero_openfoam": (
        "talos_ci.workers.aero_openfoam",
        "run_openfoam_worker",
        "openfoam-simplefoam:v2406:komega-sst-v1",
    ),
    "talos.workers.aero_map": (
        "talos_ci.workers.aero_map",
        "run_aero_map_worker",
        "talos-aero-map:v0.1.0:full-car-balance",
    ),
    "talos.workers.lapsim_rust": (
        "talos_ci.workers.lapsim",
        "run_lapsim_worker",
        "talos-lapsim-rust:v0.1.0:qss-ggv-rk2",
    ),
    "talos.workers.lapsim": (
        "talos_ci.workers.lapsim",
        "run_lapsim_worker",
        "talos-lapsim-rust:v0.1.0:qss-ggv-rk2",
    ),
}


def get_worker_digest(worker_name: str) -> str:
    """Return pinned solver digest without importing worker dependencies."""
    if worker_name not in _WORKER_REGISTRY:
        raise ValueError(
            f"Unknown worker '{worker_name}'. Available Phase 2 workers: {sorted(_WORKER_REGISTRY)}"
        )
    return _WORKER_REGISTRY[worker_name][2]


def load_worker_fn(worker_name: str) -> WorkerFn:
    """Lazily import and return the stage worker callable (only invoked on cache miss)."""
    if worker_name not in _WORKER_REGISTRY:
        raise ValueError(
            f"Unknown worker '{worker_name}'. Available Phase 2 workers: {sorted(_WORKER_REGISTRY)}"
        )
    mod_path, fn_name, _ = _WORKER_REGISTRY[worker_name]
    mod = importlib.import_module(mod_path)
    return getattr(mod, fn_name)


def resolve_worker(worker_name: str) -> tuple[WorkerFn, str]:
    """Resolve a declarative worker string from `talos.yaml` to `(fn, solver_digest)`."""
    return load_worker_fn(worker_name), get_worker_digest(worker_name)


__all__ = [
    "WorkerContext",
    "WorkerFn",
    "WorkerResult",
    "get_worker_digest",
    "load_worker_fn",
    "resolve_worker",
]
