"""Read-only format inspection for files stored in a Talos snapshot."""

from __future__ import annotations

import json
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from talos_ci.vcs import TalosRepository


def inspect_format(repo: TalosRepository, path: str, rev: str = "HEAD") -> dict[str, Any]:
    """Return the `talos.inspection.v1` report for `path` at `rev`.

    An unknown or unavailable format is a normal report. A missing path, an unknown revision
    or damaged stored content raises `RuntimeError`.
    """
    native = getattr(repo._native, "inspect_format_json", None)
    if native is None:
        raise RuntimeError("Format inspection needs a newer TalosCI native module.")
    return json.loads(native(path, rev))
