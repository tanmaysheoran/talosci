"""Mount routes and packaged Workbench assets from installed plugins."""

from __future__ import annotations

import re
from collections.abc import Iterator
from typing import Any

from fastapi import APIRouter, Depends, FastAPI, HTTPException, routing
from fastapi.responses import FileResponse

from talos_ci.plugins import WEB_ASSETS, Plugin, PluginError, load_plugins
from talos_ci.server.projects import open_repo
from talos_ci.templates import available_templates

ROUTE_PREFIX = "/api/repos/{repo}/"
_PARAMETER = re.compile(r"\{[^}]*\}")


def _routes(routes: list[Any]) -> Iterator[tuple[Any, str]]:
    expand = getattr(routing, "iter_route_contexts", iter)
    for route in expand(routes):
        yield getattr(route, "original_route", route), getattr(route, "path", None) or ""


def _operations(routes: list[Any]) -> set[tuple[str, str]]:
    return {
        (method, _PARAMETER.sub("{}", path))
        for route, path in _routes(routes)
        for method in getattr(route, "methods", None) or ()
    }


def _include_router(app: FastAPI, plugin: Plugin, router: Any) -> None:
    if not isinstance(router, APIRouter):
        raise PluginError(f"Plugin '{plugin.id}' must declare 'router' as an APIRouter.")
    for route, path in _routes(router.routes):
        if not isinstance(route, routing.APIRoute) or not path.startswith(ROUTE_PREFIX):
            raise PluginError(
                f"Plugin '{plugin.id}' route '{path}' must be an HTTP route under {ROUTE_PREFIX}"
            )
    if conflicts := sorted(_operations(app.routes) & _operations(router.routes)):
        raise PluginError(f"Plugin '{plugin.id}' redefines server routes {conflicts}.")
    app.include_router(router, dependencies=[Depends(open_repo)])


def mount_plugins(app: FastAPI) -> None:
    """Add plugin routers and publish only the allowlisted assets of installed plugins."""
    assets = {}
    records = []
    for plugin in load_plugins():
        router = plugin.hook("router")
        if router is not None:
            _include_router(app, plugin, router)
        files = plugin.web_assets()
        if files:
            assets |= {(plugin.id, name): path for name, path in files.items()}
            base = f"/api/plugins/{plugin.id}"
            style = f"{base}/style.css" if "style.css" in files else None
            records.append({"id": plugin.id, "js": f"{base}/index.js", "css": style})
    registry = {"plugins": records, "templates": list(available_templates())}

    @app.get("/api/plugins", tags=["plugins"])
    def list_plugins() -> dict[str, Any]:
        return registry

    @app.get("/api/plugins/{plugin_id}/{asset}", tags=["plugins"])
    def plugin_asset(plugin_id: str, asset: str) -> FileResponse:
        path = assets.get((plugin_id, asset))
        if path is None:
            raise HTTPException(404, "Plugin asset not found.")
        return FileResponse(
            path, media_type=WEB_ASSETS[asset], headers={"Cache-Control": "no-cache"}
        )
