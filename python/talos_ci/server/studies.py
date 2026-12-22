"""Compatibility import path for `talos_openfoam.studies`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_openfoam.studies", "openfoam")
