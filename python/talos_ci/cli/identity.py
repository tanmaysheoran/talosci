from __future__ import annotations

from pathlib import Path

import typer

from talos_ci import (
    TalosRepository,
)

from .application import _emit_json, _open_repo, app, err_console


@app.command("config")
def config_cmd(
    key: str | None = typer.Argument(
        None,
        help="Identity, core.editor, history.record_offset, gc.retention_days, compute.gpu, "
        "compute.backend or codec preferences. codec.adaptive takes auto, true or false: "
        "auto compares storage costs for STEP files, and true does so for every file.",
    ),
    value: str | None = typer.Argument(None, help="Value to set."),
    global_scope: bool = typer.Option(
        False,
        "--global",
        "-g",
        help="Use ~/.config/talos/config.toml or config.toml in TALOS_CONFIG_DIR.",
    ),
    list_all: bool = typer.Option(False, "--list", "-l", help="List configured keys."),
    unset: bool = typer.Option(False, "--unset", help="Remove the key from config."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Manage identity, editor, recovery, GPU and repository codec settings.

    Set compute.backend to cuda (default) or vulkan globally or per project.
    The project value overrides the global value. compute.gpu independently
    allows GPU use (off by default).
    """
    from talos_ci.vcs import (
        global_config_get,
        global_config_list,
        global_config_set,
        global_config_unset,
    )

    def try_open_repo() -> TalosRepository | None:
        if global_scope:
            return None
        try:
            return _open_repo(repo_path)
        except RuntimeError:
            if repo_path is not None:
                raise
            return None

    if list_all:
        repo = try_open_repo()
        values = global_config_list() if (global_scope or repo is None) else repo.config_list()
        if as_json:
            _emit_json(values)
            return
        for k, v in values.items():
            typer.echo(f"{k}={v}")
        return

    if not key:
        err_console.print("[red]error:[/red] specify a config key or --list")
        raise typer.Exit(1)

    if unset:
        if global_scope:
            global_config_unset(key)
        else:
            _open_repo(repo_path).config_unset(key, global_=False)
        return

    if value is not None:
        if global_scope:
            global_config_set(key, value)
        else:
            _open_repo(repo_path).config_set(key, value, global_=False)
        return

    repo = try_open_repo()
    found = global_config_get(key) if (global_scope or repo is None) else repo.config_get(key)
    if found is None:
        raise typer.Exit(1)
    typer.echo(found)


@app.command()
def whoami(
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Display effective commit identity and logged-in Talos servers."""
    from talos_ci.remote.http import credentials
    from talos_ci.vcs import global_effective_author

    repo: TalosRepository | None = None
    try:
        repo = _open_repo(repo_path)
    except RuntimeError:
        if repo_path is not None:
            raise
    author = repo.effective_author() if repo is not None else global_effective_author()
    servers = sorted(credentials().keys())
    if as_json:
        _emit_json({"author": author, "servers": servers})
        return
    typer.echo(f"Identity: {author}")
    if servers:
        typer.echo("Logged-in servers:")
        for origin in servers:
            typer.echo(f"  {origin}")
    else:
        typer.echo("Logged-in servers: (none)")


@app.command()
def logout(url: str = typer.Argument(..., help="Talos server URL to log out from.")) -> None:
    """Remove saved personal access token for a Talos server."""
    from talos_ci.remote.http import remove_credential, server_origin

    try:
        origin = server_origin(url)
        removed = remove_credential(origin)
    except (ValueError, OSError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if removed:
        typer.echo(f"Logged out from {origin}")
    else:
        typer.echo(f"No saved credentials for {origin}")


@app.command()
def login(url: str, username: str | None = typer.Option(None, "--username", "-u")) -> None:
    """Save a personal access token for a Talos server."""
    import sys

    import httpx

    from talos_ci.remote.http import response_ok, save_credential, server_origin
    from talos_ci.vcs import global_config_get, global_config_set

    try:
        origin = server_origin(url)
        user = username or typer.prompt("Username")
        password = typer.prompt("Password", hide_input=True)
        response = httpx.post(
            f"{origin}/api/session",
            timeout=30,
            headers={"X-Talos-Request": "1"},
            json={"username": user, "password": password, "token_label": "Talos CLI"},
        )
        token = response_ok(response, origin=origin).json()["token"]
        save_credential(origin, token)
    except (httpx.HTTPError, OSError, RuntimeError, ValueError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    typer.echo(f"Logged in as {user} to {origin}")

    try:
        if not global_config_get("user.name") and not global_config_get("user.email"):
            sess = httpx.get(
                f"{origin}/api/session",
                timeout=10,
                headers={"Authorization": f"Bearer {token}"},
            )
            if sess.is_success:
                profile = sess.json().get("user") or {}
                dname = (profile.get("display_name") or "").strip()
                email = (profile.get("email") or "").strip()
                if (dname or email) and sys.stdin.isatty():
                    label = f"{dname} <{email}>" if dname and email else (dname or email)
                    if typer.confirm(
                        f"Copy server profile '{label}' to global Talos config?", default=True
                    ):
                        if dname:
                            global_config_set("user.name", dname)
                        if email:
                            global_config_set("user.email", email)
    except (httpx.HTTPError, RuntimeError, ValueError, OSError):
        pass
