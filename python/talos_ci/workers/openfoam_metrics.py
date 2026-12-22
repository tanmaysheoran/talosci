"""Compatibility import path for `talos_openfoam.openfoam_metrics`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_openfoam.openfoam_metrics", "openfoam")
