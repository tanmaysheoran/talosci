"""Check optional feature requirements without importing their libraries."""

from importlib.util import find_spec

_CI = ("yaml", "pydantic", "numpy", "pyarrow")
_MODULES = {
    "ci": _CI,
    "aero": (*_CI, "neuralfoil"),
    "lapsim": (*_CI, "talos_lapsim"),
    "server": (*_CI, "fastapi", "uvicorn", "argon2", "multipart", "websockets"),
    "mcp": (*_CI, "mcp", "fastapi", "websockets"),
    "sso": ("jwt", "cryptography"),
}


class MissingExtraError(RuntimeError):
    """An explicitly requested feature has missing optional packages."""


def require_extra(extra: str) -> None:
    missing = [name for name in _MODULES[extra] if find_spec(name) is None]
    if missing:
        raise MissingExtraError(
            f"Missing optional dependencies ({', '.join(missing)}). "
            f"Install `talosci[{extra}]` or run `uv sync --no-dev --extra {extra}` "
            "from the checkout."
        )
