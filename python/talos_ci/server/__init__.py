"""FastAPI + WebSocket backend for the `talos ui` Engineering Diff & Review Platform."""

from typing import TYPE_CHECKING

from talos_ci.server.settings import ServerSettings

if TYPE_CHECKING:
    from talos_ci.server.app import create_app
    from talos_ci.server.demo import export_static_demo_json

__all__ = ["ServerSettings", "create_app", "export_static_demo_json"]


def __getattr__(name: str):
    if name in {"create_app", "export_static_demo_json"}:
        from talos_ci._optional import require_extra

        require_extra("server")
    if name == "create_app":
        from talos_ci.server.app import create_app

        return create_app
    if name == "export_static_demo_json":
        from talos_ci.server.demo import export_static_demo_json

        return export_static_demo_json
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def __dir__() -> list[str]:
    return sorted(set(globals()) | set(__all__))
