"""Compatibility import path for `talos_lapsim_plugin.lapsim_api`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_lapsim_plugin.lapsim_api", "lapsim")
