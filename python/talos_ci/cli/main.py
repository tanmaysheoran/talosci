"""Register Talos commands for the console entry point and python -m."""

import sys

from talos_ci.cli import (  # noqa: F401
    audit,
    changes,
    history,
    identity,
    install,
    mesh,
    references,
    remotes,
    replay,
    server,
    simulation,
    workspace,
)
from talos_ci.cli.application import _show_update_notice, app

__all__ = ["_show_update_notice", "app", "sys"]

if __name__ == "__main__":
    app()
