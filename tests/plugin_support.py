"""Register test plugins as installed distributions and select tests by component."""

import os
import sys
from importlib.metadata import entry_points
from pathlib import Path

import pytest
from talos_ci import TalosRepository
from talos_ci._optional import missing_modules
from talos_ci.plugins import PLUGIN_GROUP
from talos_ci.templates import copy_template, template_path

SOURCES = Path(__file__).resolve().parent / "plugins"
PLUGIN_IDS = {
    "aero": {"motorsport"},
    "lapsim": {"lapsim"},
    "openfoam": {"openfoam"},
    "motorsport": {"motorsport", "lapsim", "openfoam"},
}


def missing_components(*components):
    installed = {entry.name for entry in entry_points(group=PLUGIN_GROUP)}
    return [
        name for name in components if missing_modules(name) or not PLUGIN_IDS[name] <= installed
    ]


def needs(*components):
    missing = missing_components(*components)
    return pytest.mark.skipif(bool(missing), reason=f"Needs the {', '.join(missing)} component")


class Distributions:
    """Add importable packages with entry-point metadata for one test."""

    def __init__(self, root, monkeypatch):
        self.root = root
        self.monkeypatch = monkeypatch

    def install(self, name, entry_points, modules=None):
        root = self.root / name
        info = root / f"{name}-1.0.dist-info"
        info.mkdir(parents=True)
        (info / "METADATA").write_text(f"Metadata-Version: 2.1\nName: {name}\nVersion: 1.0\n")
        groups = (
            f"[{group}]\n" + "".join(f"{key} = {target}\n" for key, target in targets.items())
            for group, targets in entry_points.items()
        )
        (info / "entry_points.txt").write_text("\n".join(groups))
        for module, source in (modules or {}).items():
            self.monkeypatch.delitem(sys.modules, module, raising=False)
            (root / f"{module}.py").write_text(source)
        self.expose(root)
        return root

    def expose(self, path):
        self.monkeypatch.syspath_prepend(path)
        inherited = os.environ.get("PYTHONPATH")
        self.monkeypatch.setenv(
            "PYTHONPATH", os.pathsep.join([str(path), *([inherited] if inherited else [])])
        )

    def install_fixture(self):
        self.expose(SOURCES)
        import talos_fixture

        return self.install("talos_fixture_dist", talos_fixture.ENTRY_POINTS)


def seed_template(root, name):
    repo = TalosRepository.init(root)
    copy_template(template_path(name), repo.root)
    return repo


def seed_plain(root):
    repo = TalosRepository.init(root)
    (repo.root / "notes.yaml").write_text("angle: 8\n")
    repo.add(["notes.yaml"])
    repo.commit("initial")
    return repo
