from __future__ import annotations

import copy
from collections.abc import ItemsView, Iterable, Iterator, MutableMapping, ValuesView
from functools import cache, partial
from importlib import import_module
from pathlib import Path
from threading import RLock
from typing import Any

import typer

PACKAGE = __name__.rpartition(".")[0]
COMMANDS = {
    "application": ("version", "help", "gpu"),
    "audit": ("lineage", "gc"),
    "changes": ("unstage", "restore", "reset", "rm", "mv", "show", "stash"),
    "history": ("commit", "log", "diff", "merge", "resolve"),
    "identity": ("config", "whoami", "logout", "login"),
    "install": ("install", "update"),
    "interchange": ("fsck", "archive"),
    "mesh": (),
    "references": ("branch", "switch", "reflog", "tag"),
    "remotes": ("push", "pull", "clone", "fetch"),
    "replay": ("rebase", "revert", "cherry-pick"),
    "server": ("ui", "serve", "export-demo"),
    "simulation": ("run", "circuits", "report"),
    "simulation_bisect": (),
    "workspace": ("init", "status", "add", "checkout", "hydrate", "lock", "unlock"),
    "formats": ("inspect",),
    "workspace_history": ("blame", "parameter-history", "grep"),
}
GROUPS = {
    "mesh": ("mesh",),
    "mcp": ("server",),
    "audit": ("audit",),
    "remote": ("interchange", "remotes"),
    "server": ("server",),
    "worker": ("server",),
    "git": ("interchange",),
    "bundle": ("interchange",),
    "patch": ("interchange",),
    "extension": ("interchange",),
    "signature": ("interchange",),
    "submodule": ("interchange",),
    "bisect": ("simulation_bisect",),
    "worktree": ("workspace_history",),
    "sparse-checkout": ("workspace_history",),
}
MODULES = tuple(name for name in COMMANDS if name != "application")
_LOADERS = {name: (module,) for module, names in COMMANDS.items() for name in names} | GROUPS
_MODULE_ORDER = {f"{PACKAGE}.{module}": index for index, module in enumerate(COMMANDS)}
_GROUP_ORDER = {name: index for index, name in enumerate(GROUPS)}
_LOCK = RLock()
_FAST_TYPER = typer.__version__ == "0.29.3"


def _command_name(info: Any) -> str:
    return info.name or typer.main.get_command_name(info.callback.__name__)


def _command_order(info: Any) -> int:
    return _MODULE_ORDER.get(getattr(info.callback, "__module__", None), len(_MODULE_ORDER))


def _group_order(info: Any) -> int:
    return _GROUP_ORDER.get(info.name, len(_GROUP_ORDER))


@cache
def registration_order() -> bool:
    probe = typer.core.TyperGroup(commands={"z": None, "a": None})
    return probe.list_commands(None) == ["z", "a"]


def register(names: Iterable[str] | None = None) -> None:
    modules = MODULES if names is None else {m for name in names for m in _LOADERS[name]}
    with _LOCK:
        for module in MODULES:
            if module in modules:
                import_module(f"{PACKAGE}.{module}")


def _registered_view(app: typer.Typer, names: set[str] | None = None) -> typer.Typer:
    view = copy.copy(app)
    view.info = copy.copy(app.info)
    view.info.cls = typer.core.TyperGroup
    view.registered_commands = sorted(
        (info for info in app.registered_commands if names is None or _command_name(info) in names),
        key=_command_order,
    )
    view.registered_groups = []
    for info in sorted(app.registered_groups, key=_group_order):
        if names is not None and info.name not in names:
            continue
        if info.name in GROUPS and info.typer_instance is not None:
            info = copy.copy(info)
            group = copy.copy(info.typer_instance)
            group.registered_commands = sorted(group.registered_commands, key=_command_order)
            group.registered_groups = list(group.registered_groups)
            info.typer_instance = group
        view.registered_groups.append(info)
    return view


def _process_value(original: Any, callback: Any, ctx: Any, value: Any) -> Any:
    param = original.__self__
    if (
        value is None
        and param.callback is callback
        and not param.required
        and param._runtime_param is None
    ):
        return value if callback is None else callback(ctx, param, value)
    return original(ctx, value)


def streamline_params(command: Any, params: list[Any], *, root: bool = False) -> list[Any]:
    if not _FAST_TYPER:
        return params
    for param in params:
        if (
            type(param) not in (typer.core.TyperOption, typer.core.TyperArgument)
            or "process_value" in vars(param)
            or "get_runtime_param" in vars(param)
        ):
            continue
        callback = param.callback
        descriptor = param.type_descriptor
        if (
            descriptor.annotation not in (str, bool, Path)
            or descriptor.parameter_info.parser is not None
            or descriptor.file_annotation is not None
            or param.required
            or param.multiple
            or param.nargs != 1
            or getattr(param, "prompt", None) is not None
        ):
            continue
        generated_help = (
            param is command._help_option
            and getattr(callback, "__module__", None) == "typer._click.decorators"
            and getattr(callback, "__qualname__", None) == "help_option.<locals>.show_help"
        )
        generated_completion = root and (
            getattr(callback, "__wrapped__", None)
            in (typer.completion.install_callback, typer.completion.show_callback)
        )
        if generated_help or generated_completion or (callback is None and not root):
            param.process_value = partial(_process_value, param.process_value, callback)
    return params


def _get_params(command: Any, ctx: Any) -> list[Any]:
    return streamline_params(command, type(command).get_params(command, ctx))


def _streamline_command(command: Any, modules: tuple[str, ...]) -> bool:
    cls = type(command)
    owner = getattr(command.callback, "__module__", None)
    owns_command = owner in modules
    if cls is typer.core.TyperGroup and (owner is None or owns_command):
        for child in command.commands.values():
            owns_command = _streamline_command(child, modules) or owns_command
    if cls in (typer.core.TyperCommand, typer.core.TyperGroup) and owns_command:
        if "get_params" not in vars(command):
            command.get_params = partial(_get_params, command)
        return True
    return False


class CommandTable(MutableMapping[str, Any]):
    def __init__(self, app: typer.Typer, commands: MutableMapping[str, Any]) -> None:
        self._app = app
        added = {name: command for name, command in commands.items() if name not in _LOADERS}
        groups = {name: command for name, command in added.items() if hasattr(command, "commands")}
        self._entries: dict[str, Any] = {
            **dict.fromkeys(name for names in COMMANDS.values() for name in names),
            **{name: commands[name] for name in COMMANDS["application"] if name in commands},
            **{name: command for name, command in added.items() if name not in groups},
            **dict.fromkeys(GROUPS),
            **groups,
        }
        if _FAST_TYPER:
            for name in COMMANDS["application"]:
                if name in commands:
                    _streamline_command(commands[name], (f"{PACKAGE}.application",))

    def __getitem__(self, name: str) -> Any:
        if self._entries[name] is None:
            self._resolve({name})
        return self._entries[name]

    def __setitem__(self, name: str, command: Any) -> None:
        self._entries[name] = command

    def __delitem__(self, name: str) -> None:
        del self._entries[name]

    def __iter__(self) -> Iterator[str]:
        return iter(self._entries)

    def __len__(self) -> int:
        return len(self._entries)

    def __contains__(self, name: object) -> bool:
        return name in self._entries

    def items(self) -> ItemsView[str, Any]:
        self.load()
        return super().items()

    def values(self) -> ValuesView[Any]:
        self.load()
        return super().values()

    def load(self) -> None:
        pending = {name for name, command in self._entries.items() if command is None}
        if pending:
            self._resolve(pending)

    def _resolve(self, names: set[str]) -> None:
        with _LOCK:
            names = {name for name in names if self._entries[name] is None}
            if not names:
                return
            register(names)
            view = _registered_view(self._app, names)
            built = typer.main.get_group(view).commands
            missing = names - built.keys()
            if missing:
                raise RuntimeError(f"Commands were not registered: {', '.join(sorted(missing))}")
            for name in names:
                command = built[name]
                if _FAST_TYPER:
                    _streamline_command(command, tuple(f"{PACKAGE}.{m}" for m in _LOADERS[name]))
                self._entries[name] = command
