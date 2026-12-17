"""Check optional feature requirements without importing their libraries."""

from importlib.util import find_spec

from talos_ci.updates import INSTALLER_URL, find_installation

_CI = ("yaml", "pydantic", "numpy", "pyarrow")
_MODULES = {
    "ci": _CI,
    "aero": (*_CI, "neuralfoil"),
    "lapsim": (*_CI, "talos_lapsim"),
    "server": (*_CI, "fastapi", "uvicorn", "argon2", "multipart", "websockets"),
    "mcp": (*_CI, "mcp", "fastapi", "websockets"),
    "sso": (*_CI, "fastapi", "uvicorn", "argon2", "multipart", "websockets", "jwt", "cryptography"),
    "cad": ("cascadio", "numpy", "trimesh"),
}
_MODULES["motorsport"] = (*_MODULES["aero"], *_MODULES["lapsim"])
_MODULES["all"] = tuple(dict.fromkeys(name for names in _MODULES.values() for name in names))

# In the order `talos install` lists them.
COMPONENTS = {
    "cad": "STEP and IGES tools",
    "ci": "Simulation pipelines and reports",
    "server": "Workbench server and browser UI (needs Node.js 22+ and npm)",
    "sso": "OIDC single sign-on, includes server",
    "aero": "NeuralFoil aero worker, includes ci",
    "lapsim": "Lap-time worker, includes ci",
    "motorsport": "aero and lapsim",
    "mcp": "Agent tools, includes ci",
    "all": "Every component",
}


class MissingExtraError(RuntimeError):
    """An explicitly requested feature has missing optional packages."""


def install_hint(extra: str) -> str:
    """Explain how to add a component to this copy of TalosCI."""
    if find_installation() is not None:
        return f"To add it, run:\n\n  talos install {extra}\n"
    return (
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
