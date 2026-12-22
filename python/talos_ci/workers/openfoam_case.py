"""Compatibility import path for `talos_openfoam.openfoam_case`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_openfoam.openfoam_case", "openfoam")
