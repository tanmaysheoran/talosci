"""FastAPI + WebSocket backend for the `talos ui` Engineering Diff & Review Platform."""

from talos_ci.server.app import create_app
from talos_ci.server.demo import export_static_demo_json
from talos_ci.server.settings import ServerSettings

__all__ = ["ServerSettings", "create_app", "export_static_demo_json"]
