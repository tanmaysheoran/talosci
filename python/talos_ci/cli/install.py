from __future__ import annotations

import typer
from rich.markup import escape
from rich.table import Table

from talos_ci import (
    updates,
)
from talos_ci._optional import COMPONENTS, PLUGIN_EXTRAS, missing_modules

from .application import app, console, err_console


def _run_installer(install: updates.Installation) -> None:
    import httpx

    try:
        updates.run_installer(install)
    except httpx.HTTPError as exc:
        err_console.print(f"[red]error:[/red] Could not get the installer: {escape(str(exc))}")
        raise typer.Exit(1) from exc


@app.command()
def install(
    components: list[str] = typer.Argument(
        None, help="Components to add. Leave empty to list them.", show_default=False
    ),
) -> None:
    """List optional components, or add them to this TalosCI install.

    For local plugins, build the packages with `bash scripts/build-plugins.sh`
    and set TALOS_PLUGIN_DIR to the absolute path of the wheels directory.
    """
    if not components:
        table = Table(show_header=True, header_style="bold")
        table.add_column("Component")
        table.add_column("What it adds")
        table.add_column("Installed")
        for name, summary in COMPONENTS.items():
            table.add_row(name, summary, "" if missing_modules(name) else "[green]yes[/green]")
        console.print(table)
        typer.echo("Add one or more with: talos install <component> [<component> ...]")
        return

    unknown = [name for name in components if name not in COMPONENTS]
    if unknown:
        err_console.print(
            f"[red]error:[/red] Unknown component: {escape(', '.join(unknown))}. "
            "Run `talos install` to see the list."
        )
        raise typer.Exit(1)
    new = [name for name in dict.fromkeys(components) if missing_modules(name)]
    if not new:
        typer.echo(f"Already installed: {', '.join(dict.fromkeys(components))}")
        return
    current = updates.find_installation()
    if current is None:
        extras = " ".join(f"--extra {name}" for name in new)
        build = "  bash scripts/build-plugins.sh\n" if PLUGIN_EXTRAS.intersection(new) else ""
        err_console.print(
            "[red]error:[/red] This copy was not installed with the install script, so it cannot "
            "add components itself.\nFrom a source checkout, run this with any other extras you "
            f"want to keep:\n\n{build}  uv sync --no-dev {extras}\n"
        )
        raise typer.Exit(1)
    typer.echo(f"Adding {', '.join(new)}. This also updates TalosCI to the latest {current.ref}.")
    _run_installer(updates.with_components(current, new))


@app.command()
def update(
    check: bool = typer.Option(False, "--check", help="Only say whether an update is available."),
) -> None:
    """Update TalosCI and its installed components."""
    import httpx

    current = updates.find_installation()
    if current is None:
        err_console.print(
            "[red]error:[/red] This copy was not installed with the install script, so it cannot "
            "update itself.\nFrom a source checkout, run `git pull`, then the same `uv sync` "
            "command you installed with."
        )
        raise typer.Exit(1)
    try:
        latest = updates.latest_commit(current.ref)
    except httpx.HTTPError as exc:
        err_console.print(f"[red]error:[/red] Could not check for updates: {escape(str(exc))}")
        raise typer.Exit(1) from exc
    if latest == current.commit:
        typer.echo(f"TalosCI is up to date ({current.ref}, {latest[:10]}).")
        return
    typer.echo(
        f"Update available on {current.ref}: {current.commit[:10] or 'unknown'} -> {latest[:10]}"
    )
    if check:
        typer.echo("Run `talos update` to install it.")
        return
    _run_installer(current)
