"""Example projects used by the CLI and Workbench, supplied by plugins or an operator directory."""

import os
from pathlib import Path
from shutil import copy2

from talos_ci._optional import install_hint
from talos_ci.plugins import plugin_templates

Template = str
_COMPONENT_TEMPLATES = {"f1-rear-wing", "fsae-rear-wing"}


def available_templates() -> dict[str, Path]:
    """Return example projects by slug, preferring those in TALOS_EXAMPLES_DIR."""
    templates = plugin_templates()
    if configured := os.environ.get("TALOS_EXAMPLES_DIR"):
        for config in sorted(Path(configured).glob("*/talos.yaml")):
            templates[config.parent.name] = config.parent
    return {name: templates[name] for name in sorted(templates) if templates[name].is_dir()}


def template_path(name: Template) -> Path:
    templates = available_templates()
    if name in templates:
        return templates[name]
    if name in _COMPONENT_TEMPLATES:
        raise ValueError(
            f"The '{name}' example needs the 'motorsport' component.\n"
            + install_hint("motorsport")
        )
    if not templates:
        raise ValueError(f"Unknown example '{name}'. No installed plugin provides examples.")
    raise ValueError(f"Unknown example '{name}'. Choose one of: {', '.join(templates)}.")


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
