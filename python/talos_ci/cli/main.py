from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import typer
from rich.console import Console
from rich.markup import escape
from rich.table import Table

from talos_ci import (
    TalosRepository,
    canonicalize_stl,
    core_version,
    run_mesh_bench,
    updates,
)
from talos_ci._optional import COMPONENTS, MissingExtraError, missing_modules, require_extra

console = Console()
err_console = Console(stderr=True)

app = typer.Typer(
    name="talos",
    help="TalosCI — Version control for engineering models.",
    no_args_is_help=True,
)
mesh_app = typer.Typer(
    name="mesh",
    help="Inspect, canonicalize, verify, preview, and benchmark mesh-cells-v1 artifacts.",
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
    help="Manage CAS remotes (local filesystem / NFS / S3 / Cloudflare R2 / MinIO).",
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
    help="Run a remote TalosCI compute worker daemon (Docker or Slurm HPC).",
    no_args_is_help=True,
)
app.add_typer(server_app, name="server")
server_app.add_typer(server_users, name="user")
app.add_typer(worker_app, name="worker")


def _open_repo(repo_path: Path | None = None) -> TalosRepository:
    try:
        return TalosRepository.open(repo_path or Path.cwd())
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc


def _emit_json(data: object) -> None:
    typer.echo(json.dumps(data, indent=2))


def _require_cli_extra(extra: str) -> None:
    try:
        require_extra(extra)
    except MissingExtraError as exc:
        err_console.print(f"[red]error:[/red] {escape(str(exc))}")
        raise typer.Exit(1) from exc


def _show_update_notice() -> None:
    if not sys.stderr.isatty() or os.environ.get("CI") or os.environ.get("TALOS_NO_UPDATE_CHECK"):
        return
    if updates.update_available():
        err_console.print("\nA TalosCI update is available. Run `talos update` to install it.")


@app.callback()
def main(ctx: typer.Context) -> None:
    """TalosCI command-line interface."""
    if ctx.invoked_subcommand not in {"install", "update"}:
        ctx.call_on_close(_show_update_notice)


@app.command()
def version() -> None:
    """Print TalosCI and Rust core versions."""
    typer.echo(f"talos {core_version()}")


@app.command("gpu")
def gpu_status(
    build: bool = typer.Option(False, "--build", help="Rebuild the local CUDA backend with nvcc."),
) -> None:
    """Show GPU preference and CUDA build status on this machine."""
    import shutil

    from talos_ci import _native
    from talos_ci.vcs import global_config_get

    try:
        repo = TalosRepository.open(Path.cwd())
    except RuntimeError:
        repo = None
    try:
        setting = repo.config_get("compute.gpu") if repo else global_config_get("compute.gpu")
        typer.echo(f"Use GPU when available: {'yes' if setting == 'true' else 'no'}")
        if repo:
            for key in ("codec.ugrid", "codec.polymesh_delta"):
                typer.echo(f"{key}: {repo.config_get(key)}")
        typer.echo(f"CUDA compiler: {shutil.which('nvcc') or 'not found'}")
        path = Path(_native.cuda_build() if build else _native.cuda_cache_path())
        typer.echo(f"Cached backend: {path if path.is_file() else 'not built'}")
        for key in ("TALOS_UGRID_CUDA", "TALOS_POLYMESH_CUDA"):
            if os.getenv(key):
                typer.echo(f"{key}: {os.environ[key]}")
    except RuntimeError as exc:
        typer.echo(str(exc), err=True)
        raise typer.Exit(1) from exc


def _mesh_repo(ctx: typer.Context, gpu: bool | None) -> TalosRepository:
    from talos_ci import _native

    repo = _open_repo()
    if gpu is not None:
        repo.set_gpu_preference(gpu)
    if gpu is False or (gpu is None and repo.config_get("compute.gpu") != "true"):
        return repo
    before = _native.cuda_usage()

    def report() -> None:
        ugrid, foam, fallback = (a - b for a, b in zip(_native.cuda_usage(), before))
        if ugrid or foam or fallback:
            typer.echo(
                f"CUDA calls: UGRID {ugrid}, OpenFOAM {foam}; CPU fallbacks: {fallback}",
                err=True,
            )
        else:
            typer.echo("No CUDA work performed. Check eligible codecs with `talos gpu`.", err=True)

    ctx.call_on_close(report)
    return repo


_GPU_HELP = "Override compute.gpu for this command. Use CUDA when available for eligible meshes."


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
    """List optional components, or add them to this TalosCI install."""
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
        err_console.print(
            "[red]error:[/red] This copy was not installed with the install script, so it cannot "
            "add components itself.\nFrom a source checkout, run this with any other extras you "
            f"want to keep:\n\n  uv sync --no-dev {extras}\n"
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
    typer.echo(f"Update available on {current.ref}: {current.commit[:10] or 'unknown'} -> {latest[:10]}")
    if check:
        typer.echo("Run `talos update` to install it.")
        return
    _run_installer(current)


@app.command()
def init(
    path: Path = typer.Argument(Path("."), help="Directory to initialize."),
    offline: bool = typer.Option(False, "--offline", help="Enable air-gapped zero-network mode."),
    example: str | None = typer.Option(
        None,
        "--example",
        help="Seed starter template: 'fsae-rear-wing' or 'f1-rear-wing'.",
    ),
) -> None:
    """Initialize a new standalone .talos/ repository."""
    from talos_ci.templates import copy_template, template_path

    try:
        source = template_path(example) if example else None
    except ValueError as exc:
        raise typer.BadParameter(str(exc), param_hint="--example") from exc
    try:
        repo = TalosRepository.init(path, offline=offline)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if source is not None:
        copy_template(source, repo.root)
    mode = " (offline)" if offline else ""
    ex_msg = f" with example '{example}'" if example else ""
    console.print(
        f"Initialized Talos repository in [bold]{repo.root / '.talos'}[/bold]{mode}{ex_msg}"
    )


@app.command()
def run(
    profile: str = typer.Option("fast", "--profile", "-p", help="Pipeline profile in talos.yaml."),
    commit_msg: str | None = typer.Option(
        None, "--commit", "-m", help="Commit outputs and derivations into a new Snapshot."
    ),
    actor_type: str = typer.Option(
        "human", "--actor", help="Actor attribution: 'human', 'ci', or 'agent'."
    ),
    max_atr: float | None = typer.Option(
        None, "--max-atr", help="Override maximum ATR compute budget for this run."
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Run the simulation pipeline in talos.yaml (requires the ci extra)."""
    _require_cli_extra("ci")
    from talos_ci.pipeline import run_pipeline

    repo = _open_repo()
    try:
        report = run_pipeline(
            repo,
            profile=profile,
            actor_type=actor_type,
            commit_message=commit_msg,
            max_atr_units=max_atr,
        )
    except (RuntimeError, ValueError, FileNotFoundError) as exc:
        err_console.print(f"[red]error:[/red] {escape(str(exc))}")
        raise typer.Exit(1) from exc

    if as_json:
        _emit_json(report.to_dict())
        if not report.passed:
            raise typer.Exit(1)
        return

    console.print(
        f"\n[bold]Talos CI Pipeline[/bold] — {report.project} "
        f"[dim](profile={report.profile}, regs={report.regulation_profile})[/dim]"
    )

    st_table = Table(show_header=True, header_style="bold")
    st_table.add_column("Stage")
    st_table.add_column("Worker")
    st_table.add_column("Cache")
    st_table.add_column("Time", justify="right")
    st_table.add_column("Key Metrics")

    for s in report.stages:
        cache_badge = (
            "[bold green]CACHE HIT[/bold green]" if s.cache_hit else "[cyan]COMPUTED[/cyan]"
        )
        t_str = f"{s.wall_seconds * 1000.0:.1f} ms"
        m = s.metrics
        if s.stage == "geometry":
            summary = (
                f"watertight={m.get('watertight')}, violations={m.get('legality_violations')}, "
                f"tris={m.get('triangle_count')}, {m.get('encoding')}"
            )
        elif s.stage == "aero":
            summary = (
                f"CL={m.get('cl', 0.0):.3f}, CD={m.get('cd', 0.0):.3f}, "
                f"L/D={m.get('l_over_d', 0.0):.2f}, conv={m.get('converged')}"
            )
        elif s.stage == "aero_map":
            summary = (
                f"CL={m.get('cl', 0.0):.3f}, CD={m.get('cd', 0.0):.3f}, "
                f"L/D={m.get('l_over_d', 0.0):.2f}, front_bal={m.get('front_balance_pct', 0.0):.1f}%"
            )
        elif s.stage == "lap_sim":
            summary = f"weighted_lap={m.get('weighted_lap_time_s', 0.0):.3f}s"
            for ck in ("fsae_autocross", "fsae_skidpad", "fsae_accel_75m", "monza", "spa", "monaco"):
                if f"{ck}_lap_time_s" in m:
                    summary += f", {ck}={m[f'{ck}_lap_time_s']:.2f}s"
        else:
            summary = ", ".join(f"{k}={v}" for k, v in list(m.items())[:4])
        st_table.add_row(s.stage, s.worker, cache_badge, t_str, summary)
    console.print(st_table)

    if report.gates:
        g_table = Table(show_header=True, header_style="bold")
        g_table.add_column("Gate")
        g_table.add_column("Stage")
        g_table.add_column("Severity")
        g_table.add_column("Status")
        g_table.add_column("Detail")
        color_map = {
            "pass": "bold green",
            "warn": "bold yellow",
            "fail": "bold red",
            "skipped": "dim",
        }
        for g in report.gates:
            c = color_map.get(g.status, "white")
            g_table.add_row(g.name, g.stage, g.severity, f"[{c}]{g.status.upper()}[/{c}]", g.detail)
        console.print(g_table)

    gs = report.gate_summary
    console.print(
        f"Summary: [bold]{report.total_wall_seconds * 1000.0:.1f} ms[/bold] | "
        f"cache hits={report.cache_hits}/{len(report.stages)} | "
        f"ATR={report.total_atr_units:.4f} AU | "
        f"gates: {gs['passed']} pass, {gs['warned']} warn, {gs['failed']} fail"
    )
    if report.snapshot_id:
        console.print(f"Committed snapshot [bold green]{report.snapshot_id[:12]}[/bold green]")

    if not report.passed:
        raise typer.Exit(1)


@app.command()
def circuits() -> None:
    """List built-in F1 and FSAE circuits (requires the lapsim extra)."""
    _require_cli_extra("lapsim")
    from talos_ci import builtin_circuits

    for name in builtin_circuits():
        console.print(f"  {name}")


@app.command()
def status(
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Show fast-path workspace status, active CAD locks, and lazy artifacts."""
    repo = _open_repo()
    rep = repo.status()
    if as_json:
        _emit_json(rep)
        return

    branch = rep["branch"] or "HEAD (detached)"
    head = rep["head_snapshot"][:12] if rep["head_snapshot"] else "(no commits)"
    console.print(f"On branch [bold cyan]{branch}[/bold cyan] @ {head}")

    if rep["conflicts"]:
        console.print("\n[bold red]Unresolved merge conflicts:[/bold red]")
        for c in rep["conflicts"]:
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
    paths: list[str] = typer.Argument(..., help="Paths to chunk, classify, and stage."),
    gpu: bool | None = typer.Option(None, "--gpu/--no-gpu", help=_GPU_HELP),
    lazy: bool = typer.Option(False, "--lazy", help="Mark staged artifacts for lazy hydration."),
    encoding: str = typer.Option(
        "auto",
        "--encoding",
        help="Use 'auto' for eligible STL and configured OpenFOAM/UGRID codecs, or 'raw-cdc'.",
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Chunk, classify, encode, and stage workspace artifacts."""
    if encoding not in ("auto", "raw-cdc", "mesh-cells-v1"):
        err_console.print(f"[red]error:[/red] unsupported encoding '{encoding}'")
        raise typer.Exit(2)
    repo = _mesh_repo(ctx, gpu)
    try:
        added = repo.add(paths, lazy=lazy, force_raw_cdc=(encoding == "raw-cdc"))
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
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
def commit(
    message: str = typer.Option(..., "-m", "--message", help="Snapshot commit message."),
    author: str | None = typer.Option(None, "--author", help="Override commit author."),
    tags: list[str] = typer.Option([], "--tag", help="Optional snapshot tag(s)."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Create an immutable Snapshot from staged changes."""
    repo = _open_repo()
    if author is None and not repo.has_explicit_identity() and not as_json:
        err_console.print(
            f"[dim]hint:[/dim] committing as '{repo.effective_author()}'. "
            "Configure your identity with `talos config --global user.name \"Your Name\"` "
            "and `talos config --global user.email \"you@example.com\"`."
        )
    try:
        snap_id = repo.commit(message, author=author, tags=tags)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json({"snapshot_id": snap_id, "message": message})
        return
    console.print(f"Committed snapshot [bold green]{snap_id[:12]}[/bold green]: {message}")


@app.command()
def log(
    rev: str | None = typer.Option(None, "--rev", help="Starting branch, tag, or snapshot hash."),
    limit: int = typer.Option(20, "--limit", "-n", help="Maximum snapshots to display."),
    graph: bool = typer.Option(False, "--graph", help="Show parent links."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Display Snapshot DAG history."""
    repo = _open_repo()
    try:
        entries = repo.log(rev=rev, limit=limit)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(entries)
        return
    for e in entries:
        prefix = "* " if graph else ""
        parents = (
            f" <- {', '.join(p[:8] for p in e['parents'])}"
            if graph and e["parents"]
            else ""
        )
        gs = e["gate_summary"]
        tag_str = f" [yellow]({', '.join(e['tags'])})[/yellow]" if e["tags"] else ""
        console.print(
            f"{prefix}[bold cyan]{e['id'][:12]}[/bold cyan]{tag_str} "
            f"[dim]{e['timestamp']}[/dim] {e['author']} ({e['actor_type']}){parents}\n"
            f"    {e['message']}  "
            f"[dim][gates: {gs['passed']} pass / {gs['warned']} warn / {gs['failed']} fail | "
            f"derivations: {e['derivation_count']}][/dim]"
        )


@app.command()
def branch(
    name: str | None = typer.Argument(None, help="Branch name to create."),
    delete: str | None = typer.Option(None, "-d", "--delete", help="Delete a branch."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """List, create, or delete branches."""
    repo = _open_repo()
    try:
        if delete:
            repo.branch_delete(delete)
            console.print(f"Deleted branch [bold]{delete}[/bold]")
            return
        if name:
            target = repo.branch_create(name)
            if as_json:
                _emit_json({"branch": name, "target": target})
            else:
                console.print(f"Created branch [bold cyan]{name}[/bold cyan] @ {target[:12]}")
            return
        branches = repo.branches()
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(branches)
        return
    for b in branches:
        mark = "* " if b["is_current"] else "  "
        style = "bold green" if b["is_current"] else "white"
        console.print(f"{mark}[{style}]{b['name']}[/{style}]  [dim]{b['target'][:12]}[/dim]")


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
            repo.get_ref(f"refs/heads/{target_ref}") is None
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
    """Materialize lazy unhydrated artifacts locally."""
    repo = _mesh_repo(ctx, gpu)
    try:
        done = repo.hydrate(paths or [])
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    for p in done:
        console.print(f"Hydrated [bold]{p}[/bold]")
    if not done:
        console.print("All tracked artifacts are already hydrated.")


@app.command()
def diff(
    rev_a: str = typer.Argument(..., help="Base revision (branch/tag/snapshot)."),
    rev_b: str = typer.Argument(..., help="Head revision (branch/tag/snapshot)."),
    heatmap: bool = typer.Option(False, "--heatmap", help="Include 3D deviation heatmap samples."),
    as_json: bool = typer.Option(False, "--json", help="Emit structured JSON diff."),
) -> None:
    """Compute semantic YAML numeric diff and Rust 3D STL geometry diff."""
    repo = _open_repo()
    try:
        rep = repo.diff(rev_a, rev_b, include_heatmap=heatmap)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return

    console.print(
        f"Diff [bold]{rep['base_rev']}[/bold] ({rep['base_snapshot'][:10]}) "
        f"-> [bold]{rep['head_rev']}[/bold] ({rep['head_snapshot'][:10]})"
    )
    if not rep["files"]:
        console.print("No differences.")
        return

    for f in rep["files"]:
        console.print(
            f"\n[bold cyan]{f['status'].upper():8}[/bold cyan] {f['path']} \\[{f['kind']}]"
        )
        if f.get("param_diffs"):
            table = Table(show_header=True, header_style="bold")
            table.add_column("Parameter")
            table.add_column("Old")
            table.add_column("New")
            table.add_column("Delta")
            for pd in f["param_diffs"]:
                delta_str = ""
                if pd.get("numeric_delta") is not None:
                    pct = f" ({pd['pct_delta']:+.2f}%)" if pd.get("pct_delta") is not None else ""
                    delta_str = f"{pd['numeric_delta']:+.6g}{pct}"
                table.add_row(
                    pd["key_path"],
                    str(pd.get("old_value", "-")),
                    str(pd.get("new_value", "-")),
                    delta_str,
                )
            console.print(table)
        if f.get("mesh_diff"):
            md = f["mesh_diff"]
            if md["geometry_identical"]:
                console.print("  [green]Geometry identical[/green] (re-export / presentation only)")
            else:
                console.print(
                    f"  Triangles: {md['triangle_count_a']} -> {md['triangle_count_b']} "
                    f"(+{md['added_triangles']} / -{md['removed_triangles']})"
                )
                console.print(
                    f"  Cells reused: {md['cells_reused']}/{md['cells_total_b']} "
                    f"({md['cell_reuse_ratio'] * 100.0:.1f}%) | "
                    f"Max dev: [bold]{md['max_dev_mm']:.3f} mm[/bold] | "
                    f"p95: {md['p95_dev_mm']:.3f} mm | Mean: {md['mean_dev_mm']:.3f} mm"
                )
                console.print(
                    f"  BBox delta (mm): dx={md['bbox_delta_mm'][0]:+.3f}, "
                    f"dy={md['bbox_delta_mm'][1]:+.3f}, dz={md['bbox_delta_mm'][2]:+.3f} | "
                    f"Watertight: {md['watertight_a']} -> {md['watertight_b']}"
                )


@app.command()
def merge(
    branch_name: str = typer.Argument(..., help="Branch or revision to merge into HEAD."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Structured 3-way merge for YAML/JSON + explicit binary conflict flow for CAD."""
    repo = _open_repo()
    try:
        rep = repo.merge(branch_name)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
    elif rep["status"] == "conflict":
        console.print("[bold red]Merge paused with conflicts:[/bold red]")
        for c in rep["conflicts"]:
            console.print(f"  {c['path']} ({c['kind']})")
        console.print("Run `talos resolve <path> --ours|--theirs` then `talos commit -m '...'`.")
        raise typer.Exit(1)
    else:
        snap = rep["snapshot_id"][:12] if rep["snapshot_id"] else ""
        console.print(f"Merge status: [bold green]{rep['status']}[/bold green] {snap}")


@app.command()
def resolve(
    path: str = typer.Argument(..., help="Conflicted path to resolve."),
    ours: bool = typer.Option(False, "--ours", help="Keep current branch version."),
    theirs: bool = typer.Option(False, "--theirs", help="Take incoming branch version."),
) -> None:
    """Resolve a binary CAD or structured config merge conflict."""
    if ours == theirs:
        err_console.print("[red]error:[/red] specify exactly one of --ours or --theirs")
        raise typer.Exit(2)
    repo = _open_repo()
    side = "ours" if ours else "theirs"
    try:
        repo.resolve(path, side)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(f"Resolved [bold]{path}[/bold] keeping [cyan]{side}[/cyan]")


@app.command()
def lock(
    path: str = typer.Argument(..., help="Binary CAD path to lock."),
    message: str = typer.Option("", "-m", "--message", help="Lock reason."),
    owner: str | None = typer.Option(None, "--owner", help="Override lock owner."),
) -> None:
    """Acquire an explicit checkout lock on a binary CAD file."""
    repo = _open_repo()
    try:
        rec = repo.lock(path, owner=owner, reason=message)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(f"Locked [bold magenta]{rec['path']}[/bold magenta] on {rec['branch']}")


@app.command()
def unlock(
    path: str = typer.Argument(..., help="Path to unlock."),
    force: bool = typer.Option(False, "--force", help="Force release lock held by another owner."),
) -> None:
    """Release an active binary file lock."""
    repo = _open_repo()
    try:
        repo.unlock(path, force=force)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(f"Unlocked [bold]{path}[/bold]")


@app.command()
def lineage(
    target: str = typer.Argument(..., help="Artifact path or BLAKE3 hash."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Trace backward and forward provenance through the Derivation DAG."""
    repo = _open_repo()
    try:
        rep = repo.lineage(target)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    console.print(f"Lineage for [bold]{rep['target']}[/bold] ({rep['target_hash'][:12]})")
    console.print(f"  Upstream derivations:   {len(rep['upstream'])}")
    for n in rep["upstream"]:
        console.print(f"    <- \\[{n['stage']}] {n['derivation_id'][:12]} ({n['solver']})")
    console.print(f"  Downstream derivations: {len(rep['downstream'])}")
    for n in rep["downstream"]:
        console.print(f"    -> \\[{n['stage']}] {n['derivation_id'][:12]} ({n['solver']})")


@app.command()
def gc(
    dry_run: bool = typer.Option(False, "--dry-run", help="Preview reclaimable data without deleting."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Immediately mark-and-sweep unreachable chunks, objects, layouts, and snapshots."""
    repo = _open_repo()
    rep = repo.gc(dry_run=dry_run)
    if as_json:
        _emit_json(rep)
        return
    verb = "Would reclaim" if dry_run else "Reclaimed"
    console.print(
        f"{verb} [bold]{rep['bytes_reclaimed']}[/bold] bytes "
        f"({rep['chunks_removed']} chunks, {rep['objects_removed']} objects, "
        f"{rep['layouts_removed']} layouts, {rep['snapshots_removed']} snapshots, "
        f"{rep['derivations_removed']} derivations)"
    )


# ---- `talos mesh` subcommands (MESH_CODEC_PLAN.md §10.2 & §12) ----


@mesh_app.command("inspect")
def mesh_inspect(
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Inspect storage encoding, cell count, stream sizes, predictor, and fallback reason."""
    repo = _open_repo()
    try:
        rep = repo.mesh_inspect(target)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    console.print(f"Content Hash: [bold]{rep['content_hash']}[/bold]")
    console.print(f"Encoding:     [cyan]{rep['encoding']}[/cyan]  ({rep['size_bytes']} B raw)")
    if rep["fallback_reason"]:
        console.print(f"Fallback:     [yellow]{rep['fallback_reason']}[/yellow]")
    if rep["encoding"] == "mesh-cells-v1":
        console.print(f"Geom Hash:    {rep['geom_hash']}")
        console.print(
            f"Geometry:     {rep['triangle_count']} tris | {rep['cell_count']} cells | "
            f"predictor={rep['normal_predictor']}"
        )
        console.print(
            f"Streams:      HEAD={rep['head_bytes']} B | GEOM={rep['geom_bytes']} B | "
            f"AUX={rep['aux_bytes']} B ({rep['aux_mode']}) | "
            f"ORD={rep['ord_bytes']} B ({rep['ord_mode']})"
        )
        if rep["bytes_per_triangle"] is not None:
            console.print(f"Uncomp B/tri: {rep['bytes_per_triangle']:.2f}")
    elif rep["encoding"] == "polymesh-delta-v1":
        console.print(
            f"Patch stream: {rep['total_codec_bytes']} B before CAS framing (base excluded)"
        )
    elif rep["encoding"] == "ugrid-v1":
        grid = rep["ugrid"]
        console.print(f"UGRID:        {grid['byte_order']}-endian {grid['precision']}")
        console.print(
            f"Surface:      {grid['points']} points | {grid['triangles']} triangles | "
            f"{grid['quads']} quads"
        )
        console.print(
            f"Volume:       {grid['tetrahedra']} tetrahedra | {grid['pyramids']} pyramids | "
            f"{grid['prisms']} prisms | {grid['hexahedra']} hexahedra"
        )


@mesh_app.command("canonicalize")
def mesh_canonicalize(
    in_stl: Path = typer.Argument(..., help="Input binary STL file."),
    out_stl: Path = typer.Argument(..., help="Output canonical binary STL file."),
) -> None:
    """Rewrite a binary STL in canonical order, rotation, predictor-1 normals, and zero attrs."""
    try:
        res = canonicalize_stl(in_stl, out_stl)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(
        f"Canonicalized {res['input_path']} -> [bold]{res['output_path']}[/bold] "
        f"({res['output_bytes']} B, hash={res['content_hash'][:12]})"
    )


@mesh_app.command("verify")
def mesh_verify(
    ctx: typer.Context,
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    gpu: bool | None = typer.Option(None, "--gpu/--no-gpu", help=_GPU_HELP),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Decode a stored mesh layout and verify exact content_hash match."""
    repo = _mesh_repo(ctx, gpu)
    try:
        rep = repo.mesh_verify(target)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    status_str = "[bold green]OK[/bold green]" if rep["ok"] else "[bold red]FAIL[/bold red]"
    console.print(
        f"Verify {rep['content_hash'][:12]} ({rep['encoding']}, {rep['size_bytes']} B): {status_str}"
    )


@mesh_app.command("preview")
def mesh_preview(
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    max_triangles: int = typer.Option(
        50_000, "--max-triangles", help="Target triangle budget for UI preview."
    ),
    out: Path | None = typer.Option(None, "--out", help="Optional output JSON path for Three.js."),
) -> None:
    """Decode a reduced-resolution STL or UGRID boundary preview."""
    repo = _open_repo()
    try:
        rep = repo.mesh_preview(target, max_triangles=max_triangles)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if out:
        out.write_text(json.dumps(rep))
        console.print(f"Wrote preview mesh to [bold]{out}[/bold]")
    console.print(
        f"Preview decoded: {rep['original_triangle_count']} -> "
        f"[bold cyan]{rep['preview_triangle_count']}[/bold cyan] tris "
        f"({rep['vertex_count']} verts, decimated={rep['decimated']})"
    )


@mesh_app.command("bench")
def mesh_bench(
    in_stl: Path | None = typer.Argument(None, help="Optional binary STL file to benchmark."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Benchmark mesh-cells-v1 vs raw-cdc storage, throughput, and edit reuse."""
    try:
        rep = run_mesh_bench(in_stl)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    console.print(
        f"Mesh Bench ({rep['triangle_count']} tris, {rep['raw_bytes'] / 1_048_576:.2f} MiB raw):"
    )
    console.print(
        f"  mesh-cells-v1 + Zstd: [bold green]{rep['mesh_disk_bytes_per_tri']:.2f} B/tri[/bold green] "
        f"({rep['mesh_disk_bytes'] / 1_048_576:.2f} MiB, {rep['compression_ratio_vs_raw_file']:.2f}x)"
    )
    console.print(
        f"  raw-cdc + Zstd:       {rep['raw_cdc_disk_bytes_per_tri']:.2f} B/tri "
        f"({rep['raw_cdc_disk_bytes'] / 1_048_576:.2f} MiB) | "
        f"savings: [bold]{rep['savings_vs_raw_cdc_pct']:+.1f}%[/bold]"
    )
    console.print(
        f"  Throughput:           encode={rep['encode_mesh_mb_s']:.1f} MB/s | "
        f"decode={rep['decode_mesh_mb_s']:.1f} MB/s | raw-cdc={rep['encode_raw_cdc_mb_s']:.1f} MB/s"
    )
    if rep["flap_edit_cell_reuse_ratio"] is not None:
        console.print(
            f"  Flap edit cell reuse: {rep['flap_edit_cell_reuse_ratio'] * 100.0:.1f}%"
        )


# ---- `talos ui`, `talos export-demo`, `talos report`, `talos mcp serve` (PLAN.md §2.5 & §2.6) ----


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
    """Launch the local engineering Workbench (requires the server extra)."""
    import webbrowser

    _require_cli_extra("server")
    import uvicorn

    from talos_ci.server import ServerSettings, create_app

    initial = repo_path
    if initial is None:
        try:
            initial = TalosRepository.open().root
        except RuntimeError:
            pass
    settings = ServerSettings(initial_project=initial)
    if host not in {"0.0.0.0", "::"}:
        from dataclasses import replace

        settings = replace(settings, local_hosts=(*settings.local_hosts, host))
    web_app = create_app(settings)
    url = f"http://{host}:{port}"
    console.print(f"Starting [bold cyan]TalosCI Workbench[/bold cyan] at {url}")
    if open_browser:
        webbrowser.open(url)
    uvicorn.run(web_app, host=host, port=port)


@app.command()
def serve(
    data: Path = typer.Option(..., "--data", envvar="TALOS_DATA_DIR"),
    host: str = typer.Option("127.0.0.1", "--host"),
    port: int = typer.Option(8080, "--port", "-p"),
    accounts: bool = typer.Option(
        False, "--accounts", envvar="TALOS_ACCOUNTS", help="Require accounts for a shared server.",
    ),
    allow_docker_workers: bool = typer.Option(
        False,
        "--allow-docker-workers",
        envvar="TALOS_ALLOW_DOCKER_WORKERS",
        help="Opt-in: execute real OpenFOAM CFD containers on the server host Docker daemon (trusted team servers only).",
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
    """Serve Workbench projects, with optional login (requires the server extra)."""
    _require_cli_extra("server")
    import uvicorn

    from talos_ci.server import ServerSettings, create_app

    images = tuple(docker_image) if docker_image else ("opencfd/openfoam-default:2406",)
    settings = ServerSettings(
        data_dir=data,
        accounts_enabled=accounts,
        allow_docker_workers=allow_docker_workers,
        docker_images=images,
        work_dir=work_dir,
        worker_execution_mode=worker_mode,
        worker_secret=worker_secret,
    )
    uvicorn.run(create_app(settings), host=host, port=port)


@worker_app.command("start")
def worker_start(
    server: str = typer.Option(..., "--server", "-s", envvar="TALOS_SERVER_URL", help="TalosCI server base URL."),
    name: str | None = typer.Option(None, "--name", help="Human-readable worker name."),
    token: str | None = typer.Option(None, "--token", envvar="TALOS_TOKEN", help="Personal access token (defaults to saved `talos login` token)."),
    worker_secret: str | None = typer.Option(None, "--worker-secret", envvar="TALOS_WORKER_SECRET", help="Shared worker registration secret."),
    executor: str = typer.Option("docker", "--executor", help="Executor backend: 'docker', 'slurm', or 'local'."),
    cpus: int = typer.Option(4, "--cpus", help="Maximum CPU cores advertised by this worker."),
    memory_gb: int = typer.Option(8, "--memory-gb", help="Maximum RAM (GB) advertised by this worker."),
    cache_dir: Path | None = typer.Option(None, "--cache-dir", help="Local persistent CAS cache directory."),
    docker_image: list[str] | None = typer.Option(None, "--docker-image", help="Allowed OpenFOAM Docker image(s)."),
    slurm_partition: str | None = typer.Option(None, "--slurm-partition", help="Slurm partition name (when --executor slurm)."),
    slurm_account: str | None = typer.Option(None, "--slurm-account", help="Slurm billing account (when --executor slurm)."),
    slurm_runtime: str = typer.Option("apptainer", "--slurm-runtime", help="Container runtime on Slurm nodes: apptainer, singularity, docker, or native."),
    once: bool = typer.Option(False, "--once", help="Poll and execute at most one job, then exit."),
) -> None:
    """Run a remote pipeline and CFD worker (requires the ci extra)."""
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
        docker_images=list(docker_image) if docker_image else ["opencfd/openfoam-default:2406"],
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
    try:
        dest = export_static_demo_json(
            repo,
            base_ref,
            head_ref,
            out,
            max_preview_triangles=max_triangles,
        )
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    size_kb = dest.stat().st_size / 1024.0
    console.print(
        f"Exported static interactive 3D demo bundle -> [bold]{dest}[/bold] ({size_kb:.1f} KiB)"
    )


@app.command()
def report(
    base_ref: str = typer.Argument(..., help="Base revision (branch/tag/snapshot)."),
    head_ref: str = typer.Argument(..., help="Head revision (branch/tag/snapshot)."),
    fmt: str = typer.Option(
        "markdown",
        "--format",
        "-f",
        help="Report format: 'markdown' (engineering PR review) or 'fsae_design' (FSAE design brief).",
    ),
    fsae_design: bool = typer.Option(
        False,
        "--fsae-design",
        help="Shortcut for --format fsae_design (Formula Student Design Event justification).",
    ),
    as_html: bool = typer.Option(
        False,
        "--html",
        help="Emit a self-contained printable HTML/PDF FSAE Design Event evidence pack.",
    ),
    out: Path | None = typer.Option(None, "--out", "-o", help="Write report to file instead of stdout."),
    repo_path: Path | None = typer.Option(
        None, "--repo", help="Path to Talos repository (defaults to cwd)."
    ),
) -> None:
    """Generate an engineering report in Markdown or HTML (requires the ci extra)."""
    _require_cli_extra("ci")
    from talos_ci.report import generate_fsae_design_html, generate_review_report

    eff_fmt = "fsae_design" if fsae_design else fmt
    if eff_fmt not in ("markdown", "fsae_design"):
        err_console.print(
            f"[red]error:[/red] unknown format '{eff_fmt}' (use 'markdown' or 'fsae_design')"
        )
        raise typer.Exit(2)

    want_html = as_html or (out is not None and out.suffix.lower() in (".html", ".htm"))
    repo = _open_repo(repo_path)
    try:
        if want_html:
            content = generate_fsae_design_html(repo, base_ref, head_ref)
        else:
            content = generate_review_report(
                repo,
                base_ref,
                head_ref,
                format="fsae_design" if eff_fmt == "fsae_design" else "markdown",
            )
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if out is not None:
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(content)
        console.print(f"Wrote engineering report -> [bold]{out}[/bold]")
    else:
        typer.echo(content)


# ---- `talos audit` (Tamper-Evident BLAKE3 Hash-Chained ATR Ledger, PLAN.md §2.4) ----


@audit_app.command("verify")
def audit_verify(
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Walk `.talos/audit/ledger.sqlite` and verify cryptographic BLAKE3 hash-chain integrity."""
    repo = _open_repo(repo_path)
    rep = repo.audit_verify()
    if as_json:
        _emit_json(rep)
        if not rep["valid"]:
            raise typer.Exit(1)
        return
    if rep["valid"]:
        console.print(
            f"[bold green]AUDIT CHAIN VERIFIED[/bold green] "
            f"({rep['total_events']} immutable events | head={rep['head_hash'][:16]})"
        )
    else:
        err_console.print(
            f"[bold red]AUDIT CHAIN TAMPERED[/bold red] at seq={rep['first_corrupt_seq']}: "
            f"{rep['error']}"
        )
        raise typer.Exit(1)


@audit_app.command("summary")
def audit_summary(
    actor_type: str | None = typer.Option(
        None, "--actor", help="Filter recent events by actor: 'human', 'ci', or 'agent'."
    ),
    limit: int = typer.Option(25, "--limit", "-n", help="Max recent events to display."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Show ATR compute utilization by actor and hash-chain verification status."""
    repo = _open_repo(repo_path)
    rep = repo.audit_summary(actor_type=actor_type, limit=limit)
    if as_json:
        _emit_json(rep)
        return
    v = rep["verification"]
    badge = "[bold green]VALID[/bold green]" if v["valid"] else "[bold red]TAMPERED[/bold red]"
    console.print(
        f"Audit Ledger: {badge} | events={rep['total_events']} | "
        f"ATR={rep['total_atr_units']:.4f} AU | wall={rep['total_wall_seconds']:.2f}s"
    )
    tbl = Table(show_header=True, header_style="bold")
    tbl.add_column("Actor")
    tbl.add_column("Events", justify="right")
    tbl.add_column("Derivations", justify="right")
    tbl.add_column("Snapshots", justify="right")
    tbl.add_column("ATR (AU)", justify="right")
    tbl.add_column("Wall (s)", justify="right")
    for actor, stats in rep["by_actor"].items():
        tbl.add_row(
            actor,
            str(stats["events"]),
            str(stats["derivations"]),
            str(stats["snapshots"]),
            f"{stats['atr_units']:.4f}",
            f"{stats['wall_seconds']:.2f}",
        )
    console.print(tbl)


# ---- `talos remote`, `push`, `pull`, `clone` (Pluggable CAS Remote Sync, PLAN.md §4) ----


@remote_app.command("add")
def remote_add(
    name: str = typer.Argument(..., help="Remote alias (e.g. origin)."),
    url: str = typer.Argument(..., help="Remote URL (`file:///path`, `/path`, or `s3://bucket/prefix`)."),
    endpoint: str | None = typer.Option(
        None, "--endpoint", help="Custom S3 endpoint URL (for MinIO or Cloudflare R2)."
    ),
    region: str | None = typer.Option(None, "--region", help="S3 region (default: auto)."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Register a CAS remote in `.talos/config.toml`."""
    repo = _open_repo(repo_path)
    spec = repo.remote_add(name, url, endpoint=endpoint, region=region)
    console.print(f"Added remote [bold cyan]{name}[/bold cyan] -> {spec['url']}")


@remote_app.command("list")
def remote_list(
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """List configured CAS remotes."""
    repo = _open_repo(repo_path)
    remotes = repo.remote_list()
    if as_json:
        _emit_json(remotes)
        return
    if not remotes:
        console.print("No remotes configured.")
        return
    for name, spec in remotes.items():
        ep = f" (endpoint={spec['endpoint']})" if spec.get("endpoint") else ""
        console.print(f"  [bold cyan]{name}[/bold cyan]  {spec['url']}{ep}")


@remote_app.command("remove")
def remote_remove(
    name: str = typer.Argument(..., help="Remote alias to remove."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Remove a configured remote."""
    repo = _open_repo(repo_path)
    if repo.remote_remove(name):
        console.print(f"Removed remote [bold]{name}[/bold]")
    else:
        err_console.print(f"[red]error:[/red] unknown remote '{name}'")
        raise typer.Exit(1)


@app.command("config")
def config_cmd(
    key: str | None = typer.Argument(None, help="user.name, user.email, compute.gpu, codec.ugrid or codec.polymesh_delta."),
    value: str | None = typer.Argument(None, help="Value to set."),
    global_scope: bool = typer.Option(False, "--global", "-g", help="Read/write global ~/.config/talos/config.toml."),
    list_all: bool = typer.Option(False, "--list", "-l", help="List configured keys."),
    unset: bool = typer.Option(False, "--unset", help="Remove the key from config."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Manage identity, GPU preferences and repository mesh codecs."""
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
        except typer.Exit:
            if repo_path is not None:
                raise
            return None

    try:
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
    except (RuntimeError, ValueError, OSError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc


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
    except typer.Exit:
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
            f"{origin}/api/session", timeout=30, headers={"X-Talos-Request": "1"},
            json={"username": user, "password": password, "token_label": "Talos CLI"},
        )
        token = response_ok(response, origin=origin).json()["token"]
        save_credential(origin, token)
    except (httpx.HTTPError, OSError, RuntimeError, ValueError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    typer.echo(f"Logged in as {user} to {origin}")

    # If no global identity is configured, offer to copy server profile fields.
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
                    if typer.confirm(f"Copy server profile '{label}' to global Talos config?", default=True):
                        if dname:
                            global_config_set("user.name", dname)
                        if email:
                            global_config_set("user.email", email)
    except (httpx.HTTPError, RuntimeError, ValueError, OSError):
        pass


@app.command()
def push(
    remote: str = typer.Argument("origin", help="Configured remote name or a Talos HTTP repo URL."),
    branch: str | None = typer.Argument(None, help="Branch to push (defaults to current branch)."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Push deduplicated CAS chunks, layouts, objects, and branch ref to a remote."""
    from talos_ci.remote import push_remote
    from talos_ci.remote.http import RemoteHttpError, format_push_error

    repo = _open_repo(repo_path)
    target_branch = branch or repo.status().get("branch") or "main"
    try:
        rep = push_remote(repo, remote, branch=branch)
    except RemoteHttpError as exc:
        err_console.print(f"[red]error:[/red] {format_push_error(exc, branch=target_branch)}")
        raise typer.Exit(1) from exc
    except (RuntimeError, ValueError, OSError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    console.print(
        f"Pushed [bold cyan]{rep['branch']}[/bold cyan] ({rep['snapshot_id'][:12]}) -> {rep['remote']} | "
        f"chunks: {rep['chunks_transferred']} sent / {rep['chunks_skipped']} deduped | "
        f"transferred {rep['bytes_transferred'] / 1024:.1f} KiB "
        f"(saved {rep['bytes_deduplicated'] / 1024:.1f} KiB)"
    )


@app.command()
def pull(
    remote: str = typer.Argument("origin", help="Configured remote name or a Talos HTTP repo URL."),
    branch: str | None = typer.Argument(None, help="Branch to pull (defaults to current branch)."),
    lazy: bool = typer.Option(False, "--lazy", help="Defer downloading lazy-flagged artifact chunks."),
    merge: bool = typer.Option(False, "--merge", help="Automatically 3-way merge if histories have diverged."),
    force: bool = typer.Option(False, "--force", help="Allow fast-forward checkout over uncommitted changes."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Pull deduplicated CAS chunks, layouts, objects, and branch ref from a remote."""
    from talos_ci.remote import pull_remote
    from talos_ci.remote.http import RemoteHttpError, format_push_error

    repo = _open_repo(repo_path)
    try:
        rep = pull_remote(repo, remote, branch=branch, lazy=lazy, force=force, merge=merge)
    except RemoteHttpError as exc:
        err_console.print(f"[red]error:[/red] {format_push_error(exc, branch=branch)}")
        raise typer.Exit(1) from exc
    except (RuntimeError, ValueError, OSError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    status_tag = f" [{rep['status']}]" if rep.get("status") else ""
    console.print(
        f"Pulled [bold cyan]{rep['branch']}[/bold cyan] ({rep['snapshot_id'][:12]}){status_tag} <- {rep['remote']} | "
        f"chunks: {rep['chunks_transferred']} fetched / {rep['chunks_skipped']} cached / "
        f"{rep['lazy_chunks_deferred']} lazy deferred"
    )


@app.command()
def clone(
    source_url: str = typer.Argument(..., help="Remote URL (filesystem, S3, or Talos HTTP)."),
    dest: Path | None = typer.Argument(None, help="Destination directory (defaults to repository name)."),
    branch: str | None = typer.Option(None, "--branch", "-b", help="Branch to check out (defaults to server default branch or main)."),
    lazy: bool = typer.Option(False, "--lazy", help="Perform lazy clone (defer heavy artifact chunks)."),
    endpoint: str | None = typer.Option(None, "--endpoint", help="Custom S3 endpoint URL."),
    region: str | None = typer.Option(None, "--region", help="S3 region."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Clone a Talos repository from a local/NFS, S3/R2/MinIO, or Talos HTTP remote."""
    from talos_ci.remote import clone_remote
    from talos_ci.remote.http import RemoteHttpError, format_push_error

    try:
        cloned_repo, rep = clone_remote(
            source_url, dest, branch=branch, lazy=lazy, endpoint=endpoint, region=region
        )
    except RemoteHttpError as exc:
        err_console.print(f"[red]error:[/red] {format_push_error(exc, branch=branch)}")
        raise typer.Exit(1) from exc
    except (RuntimeError, ValueError, OSError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if as_json:
        _emit_json(rep)
        return
    console.print(
        f"Cloned [bold]{source_url}[/bold] ({rep['branch']} @ {rep['snapshot_id'][:12]}) -> [bold]{cloned_repo.root}[/bold]"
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
    server_repo: str | None = typer.Option(None, "--server-repo", help="Authenticated Talos project URL."),
    server_ref: str = typer.Option("HEAD", "--server-ref", help="Revision for hosted pipeline runs."),
) -> None:
    """Start the Model Context Protocol server (requires the mcp extra)."""
    _require_cli_extra("mcp")
    from talos_ci.mcp_server import create_mcp_server

    if server_repo and (repo_path is not None or transport != "stdio"):
        raise typer.BadParameter("--server-repo uses stdio and cannot be combined with --repo.")
    root = "." if server_repo else _open_repo(repo_path).root
    server = create_mcp_server(
        root, host=host, port=port,
        server_repo=server_repo, server_ref=server_ref,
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


if __name__ == "__main__":
    app()
