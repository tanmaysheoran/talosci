from __future__ import annotations

import os
import sys
from functools import cache
from pathlib import Path
from typing import TYPE_CHECKING

import typer

from .dispatch import CommandTable, registration_order, streamline_params

if TYPE_CHECKING:
    from rich.console import Console

    from talos_ci import TalosRepository


@cache
def _shared_console(name: str) -> Console:
    from rich.console import Console

    return Console(stderr=name == "err_console")


def __getattr__(name: str):
    if name in {"console", "err_console"}:
        return _shared_console(name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


class TalosGroup(typer.core.TyperGroup):
    def parse_args(self, ctx, args):
        if args and args[0] == "push":
            args = [
                a.replace("--force-with-lease=", "--expected-lease=", 1)
                if a.startswith("--force-with-lease=")
                else a
                for a in args
            ]
        if args and args[0] in {"diff", "log"} and "--" in args:
            end = args.index("--")
            ctx.meta["paths"] = args[end + 1 :]
            args = args[:end]
        return super().parse_args(ctx, args)

    def invoke(self, ctx):
        try:
            return super().invoke(ctx)
        except (typer.Exit, typer.Abort):
            raise
        except (RuntimeError, ValueError, OSError) as exc:
            typer.echo(f"error: {exc}", err=True)
            raise typer.Exit(1) from exc


class _DeferredTalosGroup(TalosGroup):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.commands = CommandTable(app, self.commands)

    def list_commands(self, ctx):
        if registration_order():
            return list(self.commands)
        return super().list_commands(ctx)

    def get_params(self, ctx):
        return streamline_params(self, super().get_params(ctx), root=True)

    def format_help(self, ctx, formatter):
        self.commands.load()
        return super().format_help(ctx, formatter)


def edit_text(text: str, *, repo=None, editor: str | None = None) -> str | None:
    import shlex
    import subprocess
    import tempfile

    cmd_str = (
        editor
        or (repo.config_get("core.editor") if repo is not None else None)
        or os.getenv("VISUAL")
        or os.getenv("EDITOR")
        or ("notepad" if os.name == "nt" else "vi")
    )
    with tempfile.NamedTemporaryFile(
        mode="w+", encoding="utf-8", suffix=".txt", delete=False
    ) as tmp:
        tmp.write(text)
        tmp_path = Path(tmp.name)
    try:
        cmd = [*shlex.split(cmd_str, posix=(os.name != "nt")), str(tmp_path)]
        res = subprocess.run(cmd, check=False)
        if res.returncode != 0:
            return None
        return tmp_path.read_text(encoding="utf-8")
    finally:
        tmp_path.unlink(missing_ok=True)


app = typer.Typer(
    cls=_DeferredTalosGroup,
    name="talos",
    help="TalosCI — Version control for engineering models.",
    no_args_is_help=True,
)
mesh_app = typer.Typer(
    name="mesh",
    help="Inspect and verify stored meshes, preview boundaries, and canonicalize or benchmark STL.",
    no_args_is_help=True,
)
mcp_app = typer.Typer(
    name="mcp",
    help="Run the first-class TalosCI Model Context Protocol (MCP) server for AI engineering agents.",
    no_args_is_help=True,
)
audit_app = typer.Typer(
    name="audit",
    help="Verify and inspect the tamper-evident BLAKE3 hash-chained FIA ATR audit ledger.",
    no_args_is_help=True,
)
remote_app = typer.Typer(
    name="remote",
    help="Manage CAS remotes (filesystem, SSH, hosted HTTP, or S3-compatible storage).",
    no_args_is_help=True,
)
app.add_typer(mesh_app, name="mesh")
app.add_typer(mcp_app, name="mcp")
app.add_typer(audit_app, name="audit")
app.add_typer(remote_app, name="remote")
server_app = typer.Typer(help="Manage a hosted Talos server.")
server_users = typer.Typer(help="Manage server users on the host.")
worker_app = typer.Typer(
    name="worker",
    help="Run a remote TalosCI compute worker with Docker, Slurm, or a local executor.",
    no_args_is_help=True,
)
app.add_typer(server_app, name="server")
server_app.add_typer(server_users, name="user")
app.add_typer(worker_app, name="worker")


def _open_repo(repo_path: Path | None = None) -> TalosRepository:
    from talos_ci import TalosRepository

    return TalosRepository.open(repo_path or Path.cwd())


def _emit_json(data: object) -> None:
    import json

    typer.echo(json.dumps(data, indent=2))


def _require_cli_extra(extra: str) -> None:
    from talos_ci._optional import MissingExtraError, require_extra

    try:
        require_extra(extra)
    except MissingExtraError as exc:
        from rich.markup import escape

        _shared_console("err_console").print(f"[red]error:[/red] {escape(str(exc))}")
        raise typer.Exit(1) from exc


def _show_update_notice() -> None:
    if not sys.stderr.isatty() or os.environ.get("CI") or os.environ.get("TALOS_NO_UPDATE_CHECK"):
        return
    from talos_ci import updates

    if updates.update_available():
        _shared_console("err_console").print(
            "\nA TalosCI update is available. Run `talos update` to install it."
        )


@app.callback()
def main(ctx: typer.Context) -> None:
    """TalosCI command-line interface."""
    if ctx.invoked_subcommand not in {"help", "install", "update"}:
        ctx.call_on_close(_show_update_notice)


@app.command()
def version() -> None:
    """Print TalosCI and Rust core versions."""
    from talos_ci import core_version

    typer.echo(f"talos {core_version()}")


@app.command("help")
def command_help(
    ctx: typer.Context,
    command: list[str] | None = typer.Argument(
        None, help="Command path, for example: mesh verify."
    ),
) -> None:
    """List commands or show help for a command without running it."""
    page = ctx.find_root()
    for name in command or ():
        child = getattr(page.command, "commands", {}).get(name)
        if child is None:
            ctx.fail(f"No such command '{name}' under '{page.command_path}'.")
        page = typer.Context(child, info_name=name, parent=page)
    typer.echo(page.get_help())


@app.command("gpu")
def gpu_status(
    build: bool = typer.Option(
        False, "--build", help="Rebuild the CUDA plugin with nvcc (CUDA only)."
    ),
) -> None:
    """Show GPU permission, the selected compute.backend, and its plugin status.

    Vulkan plugins are built separately: https://docs.talosci.com/handbook/compute/
    """
    import shutil

    from talos_ci import TalosRepository, _native
    from talos_ci.vcs import global_config_get

    try:
        repo = TalosRepository.open(Path.cwd())
    except RuntimeError:
        repo = None
    try:
        get_config = repo.config_get if repo else global_config_get
        setting = get_config("compute.gpu")
        backend = get_config("compute.backend") or "cuda"
        typer.echo(f"Use GPU when available: {'yes' if setting == 'true' else 'no'}")
        typer.echo(f"GPU backend: {backend}")
        if repo:
            for key in ("codec.ugrid", "codec.polymesh_delta"):
                typer.echo(f"{key}: {repo.config_get(key)}")
        if backend == "vulkan":
            if build:
                typer.echo(
                    "Vulkan plugins are built separately. See the optional plugin build instructions: "
                    "https://docs.talosci.com/handbook/compute/",
                    err=True,
                )
                raise typer.Exit(1)
            typer.echo("OpenFOAM: CPU only")
            for key in ("TALOS_UGRID_VULKAN", "TALOS_STL_VULKAN"):
                _show_gpu_plugin(key)
            return
        typer.echo(f"CUDA compiler: {shutil.which('nvcc') or 'not found'}")
        path = Path(_native.cuda_build() if build else _native.cuda_cache_path())
        typer.echo(f"Cached backend: {path if path.is_file() else 'not built'}")
        for key in ("TALOS_UGRID_CUDA", "TALOS_POLYMESH_CUDA", "TALOS_STL_CUDA"):
            _show_gpu_plugin(key)
    except RuntimeError as exc:
        typer.echo(str(exc), err=True)
        raise typer.Exit(1) from exc


def _show_gpu_plugin(key: str) -> None:
    value = os.getenv(key)
    if not value:
        status = "not set"
    elif not Path(value).is_absolute():
        status = f"{value} (requires an absolute path)"
    elif not Path(value).is_file():
        status = f"{value} (file not found)"
    else:
        status = f"{value} (configured)"
    typer.echo(f"{key}: {status}")


def _mesh_repo(ctx: typer.Context, gpu: bool | None) -> TalosRepository:
    from talos_ci import _native

    repo = _open_repo()
    if gpu is not None:
        repo.set_gpu_preference(gpu)
    if gpu is False or (gpu is None and repo.config_get("compute.gpu") != "true"):
        return repo
    backend = repo.config_get("compute.backend") or "cuda"
    label = "Vulkan" if backend == "vulkan" else "CUDA"
    before = _native.gpu_usage()

    def report() -> None:
        ugrid, foam, stl, fallback = (a - b for a, b in zip(_native.gpu_usage(), before))
        if ugrid or foam or stl or fallback:
            counts = f"UGRID {ugrid}"
            if backend == "cuda":
                counts += f", OpenFOAM {foam}"
            if backend == "vulkan" or stl:
                counts += f", STL {stl}"
            typer.echo(f"{label} calls: {counts}; CPU fallbacks: {fallback}", err=True)
        else:
            typer.echo(
                f"No {label} work performed. Check eligible codecs with `talos gpu`.", err=True
            )

    ctx.call_on_close(report)
    return repo


_GPU_HELP = "Override compute.gpu for this command. Eligible work uses compute.backend."
