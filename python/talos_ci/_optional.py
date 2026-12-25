"""Check optional feature requirements without importing their libraries."""

import sys
from importlib import import_module
from importlib.util import find_spec
from types import ModuleType

from talos_ci.updates import INSTALLER_URL, find_installation

_CI = ("yaml", "pydantic", "numpy", "pyarrow")
_MODULES = {
    "ci": _CI,
    "aero": (*_CI, "talos_motorsport", "neuralfoil"),
    "lapsim": (*_CI, "talos_lapsim", "talos_lapsim_plugin"),
    "openfoam": (*_CI, "talos_openfoam"),
    "server": (*_CI, "fastapi", "uvicorn", "argon2", "multipart", "websockets"),
    "mcp": (*_CI, "mcp", "fastapi", "websockets"),
    "sso": (*_CI, "fastapi", "uvicorn", "argon2", "multipart", "websockets", "jwt", "cryptography"),
    "cad": ("cascadio", "numpy", "trimesh", "OCP"),
    "fluent": ("h5py", "numpy"),
}
_MODULES["motorsport"] = tuple(
    dict.fromkeys((*_MODULES["aero"], *_MODULES["lapsim"], *_MODULES["openfoam"]))
)
_MODULES["all"] = tuple(dict.fromkeys(name for names in _MODULES.values() for name in names))
PLUGIN_EXTRAS = frozenset({"aero", "lapsim", "openfoam", "motorsport", "all"})

COMPONENTS = {
    "cad": "STEP and IGES tools; FreeCAD BRep previews",
    "fluent": "Fluent HDF5 mesh and result previews in Workbench",
    "ci": "Simulation pipelines and reports",
    "server": "Workbench server and browser UI (needs Node.js 22+ and npm)",
    "sso": "OIDC single sign-on, includes server",
    "aero": "Wing geometry, NeuralFoil aero and design reports, includes ci",
    "lapsim": "Lap-time worker and track tools, includes ci",
    "openfoam": "OpenFOAM CFD workers and studies, includes ci",
    "motorsport": "aero, lapsim and openfoam",
    "mcp": "Agent tools, includes ci",
    "all": "Every component",
}


class MissingExtraError(RuntimeError):
    """An explicitly requested feature has missing optional packages."""


class MissingComponentError(ModuleNotFoundError, MissingExtraError):
    """An import needs a component that is distributed separately from the host."""


def install_hint(extra: str) -> str:
    """Explain how to add a component to this copy of TalosCI."""
    preparation = ""
    if extra in PLUGIN_EXTRAS:
        preparation = (
            "Build the local plugin packages with `bash scripts/build-plugins.sh` in the "
            "TalosCI checkout. For the installer, export TALOS_PLUGIN_DIR=\"$PWD/wheels\".\n"
        )
    if find_installation() is not None:
        return preparation + f"To add it, run:\n\n  talos install {extra}\n"
    return preparation + (
        "To add it, run this with any other components you want to keep:\n\n"
        f"  curl -fsSL {INSTALLER_URL} | sh -s -- {extra}\n\n"
        f"From a source checkout, run `uv sync --no-dev --extra {extra}` instead."
    )


def missing_modules(extra: str) -> list[str]:
    return [name for name in _MODULES[extra] if find_spec(name) is None]


def require_extra(extra: str) -> None:
    missing = missing_modules(extra)
    if missing:
        raise MissingExtraError(
            f"The '{extra}' component is not installed (missing {', '.join(missing)}).\n"
            + install_hint(extra)
        )


def import_component(module: str, extra: str) -> ModuleType:
    """Import a module shipped by a component, or explain how to install that component."""
    package = module.partition(".")[0]
    try:
        return import_module(module)
    except ModuleNotFoundError as exc:
        if find_spec(package) is not None:
            raise
        raise MissingComponentError(
            f"'{module}' needs the '{extra}' component.\n" + install_hint(extra), name=package
        ) from exc


def alias_module(name: str, target: str, extra: str) -> None:
    """Serve a component module under the import path it had before it moved out of the host."""
    sys.modules[name] = import_component(target, extra)
