"""TalosCI — Engineering Version Control & Simulation CI/CD Platform."""

from talos_ci._native import blake3_hex, core_version
from talos_ci.vcs import TalosRepository, canonicalize_stl, generate_wing_stl, run_mesh_bench

__all__ = [
    "TalosRepository",
    "blake3_hex",
    "canonicalize_stl",
    "core_version",
    "generate_wing_stl",
    "run_mesh_bench",
]
__version__ = core_version()
