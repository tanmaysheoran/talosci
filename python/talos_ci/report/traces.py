"""Compatibility import path for `talos_lapsim_plugin.traces`."""

from talos_ci._optional import alias_module

alias_module(__name__, "talos_lapsim_plugin.traces", "lapsim")
