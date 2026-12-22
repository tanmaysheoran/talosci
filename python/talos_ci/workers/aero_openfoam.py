"""Compatibility import path for `talos_openfoam.aero_openfoam`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_openfoam.aero_openfoam", "openfoam")
