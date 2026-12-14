"""FastAPI + WebSocket backend for the `talos ui` Engineering Diff & Review Platform."""

from talos_ci.server.app import create_app, export_static_demo_json

__all__ = ["create_app", "export_static_demo_json"]
