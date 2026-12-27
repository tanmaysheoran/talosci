from __future__ import annotations

from pathlib import Path

import typer

from .application import (
    _open_repo,
    _require_cli_extra,
    app,
    console,
    err_console,
    mcp_app,
    server_users,
    worker_app,
)


@app.command()
def ui(
    host: str = typer.Option("127.0.0.1", "--host", help="Bind host address."),
    port: int = typer.Option(8080, "--port", "-p", help="Bind TCP port."),
    open_browser: bool = typer.Option(
        False, "--open/--no-open", help="Open the UI in the default browser."
    ),
    repo_path: Path | None = typer.Option(
        None, "--repo", help="Path to Talos repository (defaults to cwd)."
    ),
) -> None:
    """Launch the local engineering Workbench (requires the server extra).

    In Projects, remove a folder from the list or permanently delete the
    project, its files and local history after confirming the project name.
    """
    import webbrowser

    _require_cli_extra("server")
    import uvicorn

    from talos_ci.server import ServerSettings, create_app

    settings = ServerSettings(initial_project=repo_path or ".", initial_project_explicit=repo_path is not None)
    if host not in {"0.0.0.0", "::"}:
        from dataclasses import replace

        settings = replace(settings, local_hosts=(*settings.local_hosts, host))
    web_app = create_app(settings)
    url = f"http://{host}:{port}"
    console.print(f"Starting [bold cyan]TalosCI Workbench[/bold cyan] at {url}")
    if open_browser:
        webbrowser.open(url)
    uvicorn.run(web_app, host=host, port=port, proxy_headers=False)


@app.command()
def serve(
    data: Path = typer.Option(..., "--data", envvar="TALOS_DATA_DIR"),
    host: str = typer.Option("127.0.0.1", "--host"),
    port: int = typer.Option(8080, "--port", "-p"),
    accounts: bool = typer.Option(
        False,
        "--accounts",
        envvar="TALOS_ACCOUNTS",
        help="Require accounts for a shared server.",
    ),
    allow_docker_workers: bool = typer.Option(
        False,
        "--allow-docker-workers",
        envvar="TALOS_ALLOW_DOCKER_WORKERS",
        help="Opt-in: execute real CFD containers on the server host Docker daemon (trusted team servers only).",
    ),
    docker_image: list[str] | None = typer.Option(
        None,
        "--docker-image",
        help="Allowed Docker image(s) for CFD workers (defaults to opencfd/openfoam-default:2406).",
    ),
    work_dir: Path | None = typer.Option(
        None,
        "--work-dir",
        envvar="TALOS_WORK_DIR",
        help="Working directory for uploads, scratch workspaces, and CFD cases (defaults to DATA/work).",
    ),
    worker_mode: str = typer.Option(
        "hybrid",
        "--worker-mode",
        envvar="TALOS_WORKER_MODE",
        help="Execution mode for heavy runs: 'local', 'hybrid' (prefer local Docker, else remote workers), or 'remote'.",
    ),
    worker_secret: str | None = typer.Option(
        None,
        "--worker-secret",
        envvar="TALOS_WORKER_SECRET",
        help="Optional shared secret authenticating remote `talos worker` nodes.",
    ),
) -> None:
    """Serve Workbench projects, with optional login (requires the server extra).

    Install the plugins your pipelines use on the server and remote workers.
    Restart the server after changing plugins. Account servers enable batch-probe-v1,
    batch-read-v1 and batch-write-v1 by default. Set TALOS_TRANSFER_CAPABILITIES to
    a comma-separated list to override these defaults, or an empty string to disable
    batching. Add subset-v1 to the list for hosted partial history. On a disposable
    server, TALOS_GROUP_INSTALL=1 groups incoming chunks on batch writes.
    TALOS_PUBLICATION_PREFLIGHT=0 restores an extra read of every stored file
    before each hosted branch or tag update is checked and published.
    """
    _require_cli_extra("server")
    import uvicorn

    from talos_ci.server import ServerSettings, create_app
    from talos_ci.workers.docker_runner import DEFAULT_DOCKER_IMAGES

    settings = ServerSettings(
        data_dir=data,
        accounts_enabled=accounts,
        allow_docker_workers=allow_docker_workers,
        docker_images=tuple(docker_image or DEFAULT_DOCKER_IMAGES),
        work_dir=work_dir,
        worker_execution_mode=worker_mode,
        worker_secret=worker_secret,
    )
    uvicorn.run(create_app(settings), host=host, port=port)


@worker_app.command("start")
def worker_start(
    server: str = typer.Option(
        ..., "--server", "-s", envvar="TALOS_SERVER_URL", help="TalosCI server base URL."
    ),
    name: str | None = typer.Option(None, "--name", help="Human-readable worker name."),
    token: str | None = typer.Option(
        None,
        "--token",
        envvar="TALOS_TOKEN",
        help="Personal access token (defaults to saved `talos login` token).",
    ),
    worker_secret: str | None = typer.Option(
        None,
        "--worker-secret",
        envvar="TALOS_WORKER_SECRET",
        help="Shared worker registration secret.",
    ),
    executor: str = typer.Option(
        "docker", "--executor", help="Executor backend: 'docker', 'slurm', or 'local'."
    ),
    cpus: int = typer.Option(4, "--cpus", help="Maximum CPU cores advertised by this worker."),
    memory_gb: int = typer.Option(
        8, "--memory-gb", help="Maximum RAM (GB) advertised by this worker."
    ),
    cache_dir: Path | None = typer.Option(
        None, "--cache-dir", help="Local persistent CAS cache directory."
    ),
    docker_image: list[str] | None = typer.Option(
        None, "--docker-image", help="Allowed Docker image(s) for CFD workers."
    ),
    slurm_partition: str | None = typer.Option(
        None, "--slurm-partition", help="Slurm partition name (when --executor slurm)."
    ),
    slurm_account: str | None = typer.Option(
        None, "--slurm-account", help="Slurm billing account (when --executor slurm)."
    ),
    slurm_runtime: str = typer.Option(
        "apptainer",
        "--slurm-runtime",
        help="Container runtime on Slurm nodes: apptainer, singularity, docker, or native.",
    ),
    once: bool = typer.Option(False, "--once", help="Poll and execute at most one job, then exit."),
) -> None:
    """Run a remote worker with the ci extra and the server's pipeline plugins.

    Use talos login or TALOS_TOKEN for project transfers.
    """
    _require_cli_extra("ci")
    from talos_ci.worker_agent import TalosWorkerAgent

    agent = TalosWorkerAgent(
        server_url=server,
        name=name,
        token=token,
        worker_secret=worker_secret,
        cache_dir=cache_dir,
        executor=executor,
        cpus=cpus,
        memory_gb=memory_gb,
        docker_images=docker_image,
        slurm_config={
            "partition": slurm_partition,
            "account": slurm_account,
            "container_runtime": slurm_runtime,
        },
    )
    reg = agent.register()
    console.print(
        f"Registered remote worker [bold cyan]{reg['worker']['name']}[/bold cyan] "
        f"({reg['worker']['id']}, executor={executor}) -> {agent.origin}"
    )
    count = agent.run_forever(once=once)
    if once:
        console.print(f"Worker completed {count} job(s) and exited (--once).")


@server_users.command("add")
def server_user_add(
    username: str,
    data: Path = typer.Option(..., "--data", envvar="TALOS_DATA_DIR"),
    admin: bool = typer.Option(False, "--admin"),
) -> None:
    """Create a user without enabling public signup (requires the server extra)."""
    _require_cli_extra("server")
    from talos_ci.server.accounts import Accounts

    password = typer.prompt("Password", hide_input=True, confirmation_prompt=True)
    try:
        Accounts(data).add_user(username, password, admin=admin)
    except ValueError as exc:
        raise typer.BadParameter(str(exc)) from exc
    typer.echo(f"Created {username}")


@app.command("export-demo")
def export_demo(
    base_ref: str = typer.Argument(..., help="Base revision (branch/tag/snapshot)."),
    head_ref: str = typer.Argument(..., help="Head revision (branch/tag/snapshot)."),
    out: Path = typer.Option(
        Path("web/public/demo-data.json"),
        "--out",
        "-o",
        help="Output static demo JSON path (includes full 3D WebGL preview meshes).",
    ),
    max_triangles: int = typer.Option(
        30_000, "--max-triangles", help="Max triangles per 3D preview mesh in the static bundle."
    ),
    repo_path: Path | None = typer.Option(
        None, "--repo", help="Path to Talos repository (defaults to cwd)."
    ),
) -> None:
    """Export a static Workbench demo bundle (requires the server extra)."""
    _require_cli_extra("server")
    from talos_ci.server import export_static_demo_json

    repo = _open_repo(repo_path)
    dest = export_static_demo_json(
        repo,
        base_ref,
        head_ref,
        out,
        max_preview_triangles=max_triangles,
    )
    size_kb = dest.stat().st_size / 1024.0
    console.print(
        f"Exported static interactive 3D demo bundle -> [bold]{dest}[/bold] ({size_kb:.1f} KiB)"
    )


@mcp_app.command("serve")
def mcp_serve(
    transport: str = typer.Option(
        "stdio",
        "--transport",
        "-t",
        help="MCP transport: 'stdio' (default for Claude/Cursor/Codex) or 'http' (streamable HTTP).",
    ),
    host: str = typer.Option("127.0.0.1", "--host", help="Bind host for HTTP transport."),
    port: int = typer.Option(8765, "--port", "-p", help="Bind port for HTTP transport."),
    repo_path: Path | None = typer.Option(
        None, "--repo", help="Path to Talos repository (defaults to cwd)."
    ),
    server_repo: str | None = typer.Option(
        None, "--server-repo", help="Authenticated Talos project URL (stdio only; replaces --repo)."
    ),
    server_ref: str = typer.Option(
        "HEAD", "--server-ref", help="Revision for hosted pipeline runs."
    ),
) -> None:
    """Start the Model Context Protocol server (requires the mcp extra)."""
    _require_cli_extra("mcp")
    from talos_ci.mcp_server import create_mcp_server

    if server_repo and (repo_path is not None or transport != "stdio"):
        raise typer.BadParameter("--server-repo uses stdio and cannot be combined with --repo.")
    root = "." if server_repo else _open_repo(repo_path).root
    server = create_mcp_server(
        root,
        host=host,
        port=port,
        server_repo=server_repo,
        server_ref=server_ref,
    )
    if transport == "stdio":
        server.run(transport="stdio")
    elif transport in ("http", "streamable-http"):
        err_console.print(
            f"Starting [bold cyan]TalosCI MCP Server[/bold cyan] (streamable-http) "
            f"for {root} -> http://{host}:{port}/mcp"
        )
        server.run(transport="streamable-http", host=host, port=port)
    else:
        err_console.print(
            f"[red]error:[/red] unsupported transport '{transport}' (use 'stdio' or 'http')"
        )
        raise typer.Exit(2)
