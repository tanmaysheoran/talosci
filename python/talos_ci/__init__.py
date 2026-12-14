"""TalosCI — Engineering Version Control & Simulation CI/CD Platform."""

from talos_ci._native import blake3_hex, core_version
from talos_ci.pipeline import PipelineRunReport, run_pipeline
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

__all__ = [
    "PipelineRunReport",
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
