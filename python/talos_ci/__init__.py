"""TalosCI version control and optional simulation tooling for engineering models."""

from typing import TYPE_CHECKING

from talos_ci._native import StorageDurabilityError, blake3_hex, core_version
from talos_ci.vcs import (
    TalosRepository,
    builtin_circuits,
    canonicalize_stl,
    derivation_key,
    generate_wing_stl,
    run_mesh_bench,
    simulate_custom_track,
    simulate_lap,
    simulate_suite,
)

if TYPE_CHECKING:
    from talos_ci.pipeline import PipelineRunReport, run_pipeline

__all__ = [
    "PipelineRunReport",
    "StorageDurabilityError",
    "TalosRepository",
    "blake3_hex",
    "builtin_circuits",
    "canonicalize_stl",
    "core_version",
    "derivation_key",
    "generate_wing_stl",
    "run_mesh_bench",
    "run_pipeline",
    "simulate_custom_track",
    "simulate_lap",
    "simulate_suite",
]
__version__ = core_version()


def __getattr__(name: str):
    if name in {"PipelineRunReport", "run_pipeline"}:
        from talos_ci._optional import require_extra

        require_extra("ci")
        from talos_ci import pipeline

        value = getattr(pipeline, name)
        globals()[name] = value
        return value
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def __dir__() -> list[str]:
    return sorted(set(globals()) | set(__all__))
