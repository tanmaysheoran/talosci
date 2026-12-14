from __future__ import annotations

import json
import shutil
from pathlib import Path

import typer
from rich.console import Console
from rich.table import Table

from talos_ci import (
    TalosRepository,
    builtin_circuits,
    canonicalize_stl,
    core_version,
    run_mesh_bench,
    run_pipeline,
)

console = Console()
err_console = Console(stderr=True)

app = typer.Typer(
    name="talos",
    help="TalosCI — Engineering Version Control System & Simulation CI/CD Platform.",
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
app.add_typer(mesh_app, name="mesh")
app.add_typer(mcp_app, name="mcp")


def _open_repo(repo_path: Path | None = None) -> TalosRepository:
    try:
        return TalosRepository.open(repo_path or Path.cwd())
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc


def _emit_json(data: object) -> None:
    typer.echo(json.dumps(data, indent=2))


@app.callback()
def main() -> None:
    """TalosCI command-line interface."""


@app.command()
def version() -> None:
    """Print TalosCI and Rust core versions."""
    typer.echo(f"talos {core_version()}")


def _examples_root() -> Path:
    return Path(__file__).resolve().parents[3] / "assets" / "examples"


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
    try:
        repo = TalosRepository.init(path, offline=offline)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if example is not None:
        src = _examples_root() / example
        if not src.is_dir():
            err_console.print(
                f"[red]error:[/red] unknown example '{example}'. "
                "Choose 'fsae-rear-wing' or 'f1-rear-wing'."
            )
            raise typer.Exit(2)
        for item in src.rglob("*"):
            if item.is_file():
                rel = item.relative_to(src)
                dest = repo.root / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(item, dest)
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
    """Execute the declarative simulation DAG in talos.yaml with Derivation memoization & gates."""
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
        err_console.print(f"[red]error:[/red] {exc}")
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
    """List built-in F1 and FSAE circuits embedded in talos-lapsim."""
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
    paths: list[str] = typer.Argument(..., help="Paths to chunk, classify, and stage."),
    lazy: bool = typer.Option(False, "--lazy", help="Mark staged artifacts for lazy hydration."),
    encoding: str = typer.Option(
        "auto",
        "--encoding",
        help="Force encoding: 'auto' (mesh-cells-v1 for eligible STL) or 'raw-cdc'.",
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Chunk, classify, encode, and stage workspace artifacts."""
    if encoding not in ("auto", "raw-cdc", "mesh-cells-v1"):
        err_console.print(f"[red]error:[/red] unsupported encoding '{encoding}'")
        raise typer.Exit(2)
    repo = _open_repo()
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
    target_ref: str = typer.Argument(..., help="Branch, tag, or snapshot hash to check out."),
    lazy: bool = typer.Option(False, "--lazy", help="Skip materializing lazy-flagged artifacts."),
    force: bool = typer.Option(False, "--force", help="Overwrite uncommitted changes."),
) -> None:
    """Materialize a snapshot into the workspace."""
    repo = _open_repo()
    try:
        snap = repo.checkout(target_ref, lazy=lazy, force=force)
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    mode = " (lazy)" if lazy else ""
    console.print(f"Checked out [bold cyan]{target_ref}[/bold cyan] @ {snap[:12]}{mode}")


@app.command()
def hydrate(
    paths: list[str] = typer.Argument(None, help="Lazy paths to materialize (omit for all)."),
) -> None:
    """Materialize lazy unhydrated artifacts locally."""
    repo = _open_repo()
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
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Decode a stored mesh layout and verify exact content_hash match."""
    repo = _open_repo()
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
    """Decode a reduced-resolution UI preview mesh directly from GEOM cells."""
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
    """Launch the local FastAPI + React/Three.js Engineering Diff & Review UI."""
    import webbrowser

    import uvicorn

    from talos_ci.server import create_app

    repo = _open_repo(repo_path)
    web_app = create_app(repo.root)
    url = f"http://{host}:{port}"
    console.print(
        f"Starting [bold cyan]TalosCI Review UI[/bold cyan] for [bold]{repo.root}[/bold] -> {url}"
    )
    if open_browser:
        webbrowser.open(url)
    uvicorn.run(web_app, host=host, port=port)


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
    """Export a self-contained static demo bundle (with interactive 3D meshes) for read-only hosting."""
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
    out: Path | None = typer.Option(None, "--out", "-o", help="Write report to file instead of stdout."),
    repo_path: Path | None = typer.Option(
        None, "--repo", help="Path to Talos repository (defaults to cwd)."
    ),
) -> None:
    """Generate a provenance-backed Markdown engineering PR or FSAE Design Event report."""
    from talos_ci.report import generate_review_report

    if fmt not in ("markdown", "fsae_design"):
        err_console.print(f"[red]error:[/red] unknown format '{fmt}' (use 'markdown' or 'fsae_design')")
        raise typer.Exit(2)
    repo = _open_repo(repo_path)
    try:
        md = generate_review_report(
            repo,
            base_ref,
            head_ref,
            format="fsae_design" if fmt == "fsae_design" else "markdown",
        )
    except RuntimeError as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc
    if out is not None:
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(md)
        console.print(f"Wrote engineering report -> [bold]{out}[/bold]")
    else:
        typer.echo(md)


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
) -> None:
    """Start the TalosCI Model Context Protocol (MCP) server."""
    from talos_ci.mcp_server import create_mcp_server

    repo = _open_repo(repo_path)
    server = create_mcp_server(repo.root, host=host, port=port)
    if transport == "stdio":
        server.run(transport="stdio")
    elif transport in ("http", "streamable-http"):
        err_console.print(
            f"Starting [bold cyan]TalosCI MCP Server[/bold cyan] (streamable-http) "
            f"for {repo.root} -> http://{host}:{port}/mcp"
        )
        server.run(transport="streamable-http", host=host, port=port)
    else:
        err_console.print(
            f"[red]error:[/red] unsupported transport '{transport}' (use 'stdio' or 'http')"
        )
        raise typer.Exit(2)


if __name__ == "__main__":
    app()
