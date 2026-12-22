"""Compatibility import path for `talos_openfoam.openfoam_templates`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_openfoam.openfoam_templates", "openfoam")
