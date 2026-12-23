"""Register Talos commands for the console entry point and python -m."""

import sys
from importlib import import_module

from talos_ci.cli.application import _show_update_notice, app
from talos_ci.cli.dispatch import MODULES

__all__ = ["_show_update_notice", "app", "sys"]


def __getattr__(name: str):
    if name in MODULES:
        return import_module(f"talos_ci.cli.{name}")
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def __dir__() -> list[str]:
    return sorted({*globals(), *MODULES})


if __name__ == "__main__":
    app()
