"""Discover installed TalosCI plugins and combine the hooks they provide."""

from __future__ import annotations

import re
from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from importlib import import_module
from importlib.metadata import entry_points
from pathlib import Path
from typing import Any

PLUGIN_GROUP = "talos_ci.plugins.v1"
WEB_ASSETS = {"index.js": "text/javascript", "style.css": "text/css"}
_PLUGIN_ID = re.compile(r"[a-z0-9][a-z0-9_-]{0,63}")


class PluginError(RuntimeError):
    """An installed plugin is invalid or conflicts with another plugin."""


@dataclass(frozen=True)
class Plugin:
    """One entry in the `talos_ci.plugins.v1` group with lazily imported hooks."""

    id: str
    definition: Mapping[str, Any]

    def resolve(self, reference: Any) -> Any:
        """Import a `module:attribute` reference declared by this plugin."""
        module, _, attribute = str(reference).partition(":")
        try:
            return getattr(import_module(module), attribute)
        except (ImportError, AttributeError, ValueError) as exc:
            raise PluginError(f"Plugin '{self.id}' could not load '{reference}': {exc}") from exc

    def hook(self, name: str) -> Any:
        """Return the object declared for a hook, or None when the plugin omits it."""
        reference = self.definition.get(name)
        return None if reference is None else self.resolve(reference)

    def mapping(self, name: str) -> dict[str, Any]:
        value = self.definition.get(name, {})
        if not isinstance(value, Mapping):
            raise PluginError(f"Plugin '{self.id}' must declare '{name}' as a mapping.")
        return dict(value)

    def absolute_path(self, name: str, value: Any) -> Path:
        """Read a manifest path without resolving relative to the caller's workspace."""
        try:
            path = Path(value)
        except TypeError:
            path = None
        if path is None or not path.is_absolute():
            raise PluginError(f"Plugin '{self.id}' must declare '{name}' as an absolute path.")
        return path

    def web_assets(self) -> dict[str, Path]:
        """Return the packaged Workbench files, limited to the published asset names."""
        declared = self.definition.get("web")
        if declared is None:
            return {}
        root = self.absolute_path("web", declared).resolve()
        assets = {name: (root / name).resolve() for name in WEB_ASSETS if (root / name).is_file()}
        if any(path.parent != root for path in assets.values()):
            raise PluginError(f"Plugin '{self.id}' has a web asset outside its package.")
        return assets if "index.js" in assets else {}


def load_plugins() -> list[Plugin]:
    """Load every installed plugin definition in id order and reject duplicate ids."""
    found: dict[str, Plugin] = {}
    for entry in entry_points(group=PLUGIN_GROUP):
        if _PLUGIN_ID.fullmatch(entry.name) is None:
            raise PluginError(f"Invalid plugin id '{entry.name}'.")
        if entry.name in found:
            raise PluginError(f"Multiple plugins registered with name '{entry.name}'.")
        try:
            definition = entry.load()
        except (ImportError, AttributeError) as exc:
            raise PluginError(f"Plugin '{entry.name}' could not be loaded: {exc}") from exc
        if not isinstance(definition, Mapping):
            raise PluginError(f"Plugin '{entry.name}' must declare a mapping.")
        found[entry.name] = Plugin(entry.name, definition)
    return [found[name] for name in sorted(found)]


def _merge(target: dict[str, Any], values: Mapping[str, Any], plugin: Plugin, kind: str) -> None:
    conflicts = sorted(target.keys() & values.keys())
    if conflicts:
        raise PluginError(f"Plugin '{plugin.id}' redefines {kind} {conflicts}.")
    target.update(values)


def plugin_templates() -> dict[str, Path]:
    """Return packaged example projects by slug."""
    templates: dict[str, Path] = {}
    for plugin in load_plugins():
        _merge(
            templates,
            {
                slug: plugin.absolute_path(f"templates.{slug}", path)
                for slug, path in plugin.mapping("templates").items()
            },
            plugin,
            "templates",
        )
    return templates


def plugin_reports() -> dict[str, Callable[[], Callable[..., str]]]:
    """Return a loader for each report id, leaving report modules unimported."""
    reports: dict[str, Callable[[], Callable[..., str]]] = {}
    for plugin in load_plugins():
        loaders = {
            name: lambda plugin=plugin, reference=reference: plugin.resolve(reference)
            for name, reference in plugin.mapping("reports").items()
        }
        _merge(reports, loaders, plugin, "reports")
    return reports


def single_hook(name: str) -> Callable[..., Any] | None:
    """Return a hook that at most one installed plugin may provide."""
    providers = [plugin for plugin in load_plugins() if plugin.definition.get(name) is not None]
    if len(providers) > 1:
        raise PluginError(f"Plugins {[plugin.id for plugin in providers]} all provide '{name}'.")
    return providers[0].hook(name) if providers else None


def enrich_diff(
    repo: Any,
    base_ref: str,
    head_ref: str,
    *,
    include_traces: bool = True,
    max_trace_points: int = 240,
) -> dict[str, Any]:
    """Collect the domain fields that plugins add to an engineering diff."""
    fields: dict[str, Any] = {}
    for plugin in load_plugins():
        enrich = plugin.hook("enrich_diff")
        if enrich is not None:
            values = enrich(
                repo,
                base_ref,
                head_ref,
                include_traces=include_traces,
                max_trace_points=max_trace_points,
            )
            _merge(fields, values, plugin, "diff fields")
    return fields


def stage_params(
    plugins: Iterable[Plugin],
    worker_name: str,
    project: Any,
    params: dict[str, Any],
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Return the additional derivation key and worker parameters for one stage."""
    key_params: dict[str, Any] = {}
    worker_params: dict[str, Any] = {}
    for plugin in plugins:
        extend = plugin.hook("stage_params")
        if extend is not None:
            extra_key, extra_worker = extend(worker_name, project, dict(params))
            _merge(key_params, extra_key, plugin, "stage key parameters")
            _merge(worker_params, extra_worker, plugin, "stage worker parameters")
    return key_params, worker_params
