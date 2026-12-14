"""Built-in project templates used by the CLI and Workbench."""

import os
from pathlib import Path
from shutil import copy2
from typing import Literal

Template = Literal["fsae-rear-wing", "f1-rear-wing"]


def template_path(name: Template | str) -> Path:
    if name not in {"fsae-rear-wing", "f1-rear-wing"}:
        raise ValueError(f"Unknown example '{name}'. Choose 'fsae-rear-wing' or 'f1-rear-wing'.")
    configured = os.environ.get("TALOS_EXAMPLES_DIR")
    root = Path(configured) if configured else Path(__file__).resolve().parents[2] / "assets" / "examples"
    source = root / name
    if not source.is_dir():
        raise ValueError(f"The '{name}' template is not installed.")
    return source


def copy_template(source: Path, destination: Path) -> list[str]:
    paths = []
    for item in sorted(source.rglob("*")):
        if item.is_file():
            rel = item.relative_to(source)
            dest = destination / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            copy2(item, dest)
            paths.append(rel.as_posix())
    return paths
