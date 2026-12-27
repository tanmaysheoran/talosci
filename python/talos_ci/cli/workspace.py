from __future__ import annotations

from pathlib import Path

import typer

from talos_ci import (
    TalosRepository,
)

from .application import _GPU_HELP, _emit_json, _mesh_repo, _open_repo, app, console, err_console


@app.command()
def init(
    path: Path = typer.Argument(Path("."), help="Directory to initialize."),
    offline: bool = typer.Option(False, "--offline", help="Enable air-gapped zero-network mode."),
    example: str | None = typer.Option(
        None,
        "--example",
        help="Seed an example from an installed plugin, such as 'fsae-rear-wing' (motorsport).",
    ),
) -> None:
    """Initialize a new standalone .talos/ repository."""
    from talos_ci.templates import copy_template, template_path

    try:
        source = template_path(example) if example else None
    except ValueError as exc:
        raise typer.BadParameter(str(exc), param_hint="--example") from exc
    repo = TalosRepository.init(path, offline=offline)
    if source is not None:
        copy_template(source, repo.root)
    mode = " (offline)" if offline else ""
    ex_msg = f" with example '{example}'" if example else ""
    console.print(
        f"Initialized Talos repository in [bold]{repo.root / '.talos'}[/bold]{mode}{ex_msg}"
    )


@app.command()
def status(
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Show workspace status, pending mesh merges, active CAD locks, and deferred materialization."""
    from .mesh_merge_render import render_mesh_merge

    repo = _open_repo()
    rep = repo.status()
    pending_mesh = repo.pending_mesh_merge()
    if pending_mesh is not None:
        rep["mesh_merge"] = pending_mesh
    if as_json:
        _emit_json(rep)
        return

    branch = rep["branch"] or "HEAD (detached)"
    head = rep["head_snapshot"][:12] if rep["head_snapshot"] else "(no commits)"
    console.print(f"On branch [bold cyan]{branch}[/bold cyan] @ {head}")

    if tracking := rep.get("tracking"):
        upstream = tracking["upstream"]
        if tracking["upstream_missing"]:
            state = "missing"
        else:
            prefix = "diverged, " if tracking.get("diverged") else ""
            state = f"{prefix}ahead {tracking['ahead']}, behind {tracking['behind']}"
        typer.echo(f"Tracking {upstream['remote']}/{upstream['branch']} ({state})")
    if pending_mesh is not None:
        render_mesh_merge(repo, pending_mesh)
    ordinary_conflicts = [c for c in rep["conflicts"] if c["kind"] != "binary:mesh.openfoam"]
    if ordinary_conflicts:
        console.print("\n[bold red]Unresolved merge conflicts:[/bold red]")
        for c in ordinary_conflicts:
            console.print(f"  [red]conflict[/red]  {c['path']}  ({c['kind']})")
    if rep["staged"]:
        console.print("\n[bold green]Staged changes:[/bold green]")
        for s in rep["staged"]:
            hyd = " [dim](lazy)[/dim]" if s["hydration"] == "lazy" else ""
            console.print(f"  [green]{s['op']:8}[/green]  {s['path']}{hyd}")
    if rep["modified"] or rep["deleted"]:
        console.print("\n[bold yellow]Unstaged changes:[/bold yellow]")
        for p in rep["modified"]:
            console.print(f"  [yellow]modified[/yellow]  {p}")
        for p in rep["deleted"]:
            console.print(f"  [red]deleted [/red]  {p}")
    if rep["lazy_unhydrated"]:
        console.print("\n[bold blue]Lazy unhydrated artifacts:[/bold blue]")
        for p in rep["lazy_unhydrated"]:
            console.print(f"  [blue][lazy]  [/blue]  {p}")
    if rep["sparse_excluded"]:
        console.print("\n[bold blue]Sparse excluded artifacts:[/bold blue]")
        for p in rep["sparse_excluded"]:
            typer.echo(f"  [sparse] {p}")
    if rep["untracked"]:
        console.print("\n[dim]Untracked files:[/dim]")
        for p in rep["untracked"]:
            console.print(f"  {p}")
    if rep["locks"]:
        console.print("\n[bold magenta]Active binary locks:[/bold magenta]")
        for lk in rep["locks"]:
            console.print(
                f"  [magenta]locked  [/magenta]  {lk['path']}  "
                f"by {lk['owner']} on {lk['branch']} ({lk['reason']})"
            )


@app.command()
def add(
    ctx: typer.Context,
    all_paths: bool = typer.Option(
        False, "-A", "--all", help="With no paths, stage the whole workspace, including deletions."
    ),
    update: bool = typer.Option(
        False, "-u", "--update", help="Stage only tracked modifications and deletions."
    ),
    patch: bool = typer.Option(False, "-p", "--patch", help="Interactively stage text hunks."),
    paths: list[str] = typer.Argument(None, help="Paths to chunk, classify, and stage."),
    gpu: bool | None = typer.Option(None, "--gpu/--no-gpu", help=_GPU_HELP),
    lazy: bool = typer.Option(False, "--lazy", help="Mark staged artifacts for lazy hydration."),
    encoding: str = typer.Option(
        "auto",
        "--encoding",
        help="Use 'auto' for eligible codecs and adaptive storage, or force 'raw-cdc'.",
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Stage workspace artifacts. Ignore rules apply only to untracked paths."""
    if encoding not in ("auto", "raw-cdc", "mesh-cells-v1"):
        err_console.print(f"[red]error:[/red] unsupported encoding '{encoding}'")
        raise typer.Exit(2)
    repo = _mesh_repo(ctx, gpu)
    if sum((all_paths, update, patch)) > 1 or (not paths and not (all_paths or update)):
        raise typer.BadParameter("Choose paths, -A or -u.")
    if patch:
        from .changes import select_hunks

        result = {}
        for path in paths:
            selected, quit_all = select_hunks(repo, path)
            result[path] = selected
            if quit_all:
                break
        if as_json:
            _emit_json(result)
        return
    if update:
        status = repo.status()
        filters = [q.strip().removeprefix("./").rstrip("/") for q in (paths or [])]
        paths = [
            p
            for p in status["modified"] + status["deleted"]
            if not filters
            or any(q in {"", "."} or p == q or p.startswith(q + "/") for q in filters)
        ]
    added = repo.add(
        paths or (["."] if all_paths else []), lazy=lazy, force_raw_cdc=(encoding == "raw-cdc")
    )
    if as_json:
        _emit_json(added)
        return
    for item in added:
        fb = f" [dim](fallback: {item['fallback_reason']})[/dim]" if item["fallback_reason"] else ""
        console.print(
            f"staged [bold]{item['path']}[/bold] "
            f"\\[{item['kind']}] {item['encoding']} "
            f"({item['size_bytes']} B, {item['hydration']}){fb}"
        )


@app.command()
def checkout(
    ctx: typer.Context,
    target_ref: str = typer.Argument(..., help="Branch, tag, or snapshot hash to check out."),
    gpu: bool | None = typer.Option(None, "--gpu/--no-gpu", help=_GPU_HELP),
    lazy: bool = typer.Option(False, "--lazy", help="Skip materializing lazy-flagged artifacts."),
    force: bool = typer.Option(False, "--force", help="Overwrite uncommitted changes."),
) -> None:
    """Materialize a snapshot into the workspace."""
    repo = _mesh_repo(ctx, gpu)
    try:
        snap = repo.checkout(target_ref, lazy=lazy, force=force)
    except RuntimeError as exc:
        if (
            "not found" in str(exc).lower()
            and repo.get_ref(f"refs/heads/{target_ref}") is None
            and repo.get_ref(f"refs/remotes/origin/{target_ref}") is not None
        ):
            from talos_ci.remote import pull_remote

            try:
                pull_remote(repo, "origin", branch=target_ref, lazy=lazy)
                snap = repo.checkout(target_ref, lazy=lazy, force=force)
            except (RuntimeError, ValueError, OSError) as fetch_exc:
                err_console.print(f"[red]error:[/red] {fetch_exc}")
                raise typer.Exit(1) from fetch_exc
        else:
            err_console.print(f"[red]error:[/red] {exc}")
            raise typer.Exit(1) from exc
    mode = " (lazy)" if lazy else ""
    console.print(f"Checked out [bold cyan]{target_ref}[/bold cyan] @ {snap[:12]}{mode}")


@app.command()
def hydrate(
    ctx: typer.Context,
    paths: list[str] = typer.Argument(None, help="Lazy paths to materialize (omit for all)."),
    gpu: bool | None = typer.Option(None, "--gpu/--no-gpu", help=_GPU_HELP),
) -> None:
    """Materialize deferred files. Specify exact paths or omit them for all included files.

    For HTTPS, set TALOS_TRANSFER_MODE to auto (default), legacy or batch."""
    repo = _mesh_repo(ctx, gpu)
    done = repo.hydrate(paths or [])
    for p in done:
        console.print(f"Hydrated [bold]{p}[/bold]")
    if not done:
        console.print("All tracked artifacts are already hydrated.")


@app.command()
def lock(
    path: str = typer.Argument(..., help="Binary CAD path to lock."),
    message: str = typer.Option("", "-m", "--message", help="Lock reason."),
    owner: str | None = typer.Option(None, "--owner", help="Override lock owner."),
) -> None:
    """Acquire an explicit checkout lock on a binary CAD file."""
    repo = _open_repo()
    rec = repo.lock(path, owner=owner, reason=message)
    console.print(f"Locked [bold magenta]{rec['path']}[/bold magenta] on {rec['branch']}")


@app.command()
def unlock(
    path: str = typer.Argument(..., help="Path to unlock."),
    force: bool = typer.Option(False, "--force", help="Force release lock held by another owner."),
) -> None:
    """Release an active binary file lock."""
    repo = _open_repo()
    repo.unlock(path, force=force)
    console.print(f"Unlocked [bold]{path}[/bold]")
