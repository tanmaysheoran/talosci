from __future__ import annotations

from pathlib import Path

import typer
from rich.table import Table

from talos_ci.timestamps import TimeZoneView, format_timestamp

from .application import _emit_json, _open_repo, app, console, edit_text, err_console


@app.command()
def commit(
    amend: bool = typer.Option(False, "--amend"),
    no_edit: bool = typer.Option(False, "--no-edit"),
    message: str | None = typer.Option(None, "-m", "--message", help="Snapshot commit message."),
    author: str | None = typer.Option(None, "--author", help="Override commit author."),
    tags: list[str] = typer.Option([], "--tag", help="Optional snapshot tag(s)."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Create an immutable Snapshot from staged changes."""
    repo = _open_repo()
    if author is None and not repo.has_explicit_identity() and not as_json:
        err_console.print(
            f"[dim]hint:[/dim] committing as '{repo.effective_author()}'. "
            'Configure your identity with `talos config --global user.name "Your Name"` '
            'and `talos config --global user.email "you@example.com"`.'
        )
    if amend:
        if author or tags or (message and no_edit):
            raise typer.BadParameter("Amend preserves authorship. Use -m or --no-edit.")
        existing = repo.get_snapshot("HEAD")["snapshot"]["message"]
        if message is None and not no_edit:
            edited = edit_text(existing + "\n", repo=repo)
            if edited is None or not edited.strip():
                raise typer.Abort()
            message = edited.strip()
        else:
            message = message or existing
        snap_id = repo.amend(message)
    elif message and not no_edit:
        snap_id = repo.commit(message, author=author, tags=tags)
    else:
        raise typer.BadParameter("Use -m MESSAGE or --amend.")
    if as_json:
        _emit_json({"snapshot_id": snap_id, "message": message})
        return
    console.print(f"Committed snapshot [bold green]{snap_id[:12]}[/bold green]: {message}")


@app.command()
def log(
    ctx: typer.Context,
    start: str | None = typer.Argument(None, help="Starting revision or A..B range (default: HEAD)."),
    author: str | None = typer.Option(None, "--author"),
    since: str | None = typer.Option(
        None,
        "--since",
        help="Earliest snapshot time. A date or a time without an offset is UTC.",
    ),
    grep: str | None = typer.Option(None, "--grep"),
    rev: str | None = typer.Option(None, "--rev", help="Starting revision or range if START is omitted."),
    limit: int = typer.Option(20, "--limit", "-n", help="Maximum snapshots to display."),
    graph: bool = typer.Option(False, "--graph", help="Show parent links."),
    time: TimeZoneView = typer.Option(
        TimeZoneView.LOCAL,
        "--time",
        help="Show times in your zone, in UTC or as the author recorded them.",
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Display snapshot history. Add -- PATH... to show only commits affecting those paths."""
    repo = _open_repo()
    entries = repo.log(
        rev=start or rev,
        limit=limit,
        author=author,
        since=since,
        grep=grep,
        paths=ctx.meta.get("paths"),
    )
    if as_json:
        _emit_json(entries)
        return
    for e in entries:
        prefix = "* " if graph else ""
        parents = f" <- {', '.join(p[:8] for p in e['parents'])}" if graph and e["parents"] else ""
        gs = e["gate_summary"]
        tag_str = f" [yellow]({', '.join(e['tags'])})[/yellow]" if e["tags"] else ""
        console.print(
            f"{prefix}[bold cyan]{e['id'][:12]}[/bold cyan]{tag_str} "
            f"[dim]{format_timestamp(e['timestamp'], time)}[/dim] "
            f"{e['author']} ({e['actor_type']}){parents}\n"
            f"    {e['message']}  "
            f"[dim][gates: {gs['passed']} pass / {gs['warned']} warn / {gs['failed']} fail | "
            f"derivations: {e['derivation_count']}][/dim]"
        )


@app.command()
def diff(
    ctx: typer.Context,
    staged: bool = typer.Option(False, "--staged", "--cached"),
    stat: bool = typer.Option(False, "--stat"),
    names: bool = typer.Option(False, "--name-only"),
    rev_a: str | None = typer.Argument(None, help="Base revision (branch/tag/snapshot)."),
    rev_b: str | None = typer.Argument(None, help="Head revision (branch/tag/snapshot)."),
    heatmap: bool = typer.Option(False, "--heatmap", help="Include 3D deviation heatmap samples."),
    as_json: bool = typer.Option(False, "--json", help="Emit structured JSON diff."),
) -> None:
    """Compare workspace changes or revisions, with text, parameter and STL geometry diffs.

    Add -- PATH... to filter. Use --staged to compare HEAD or a revision to the index.
    """
    repo = _open_repo()
    rep = repo.diff(
        rev_a, rev_b, staged=staged, paths=ctx.meta.get("paths"), include_heatmap=heatmap
    )
    if as_json:
        _emit_json(rep)
        return

    if names:
        for item in rep["files"]:
            typer.echo(item["path"])
        return
    if stat:
        for item in rep["files"]:
            plus = item.get("insertions") or 0
            minus = item.get("deletions") or 0
            label = (
                f"{item['old_path']} -> {item['path']}"
                if item.get("old_path")
                else item["path"]
            )
            typer.echo(f" {label} | +{plus} -{minus}")
        summary = rep["stat"]
        typer.echo(
            f" {summary['files']} file(s) changed, "
            f"{summary['insertions']} insertion(s)(+), {summary['deletions']} deletion(s)(-)"
        )
        return
    typer.echo(f"Diff {rep['base_rev']} -> {rep['head_rev']}")
    if not rep["files"]:
        console.print("No differences.")
        return

    for f in rep["files"]:
        console.print(
            f"\n[bold cyan]{f['status'].upper():8}[/bold cyan] {f['path']} \\[{f['kind']}]"
        )
        if f.get("patch"):
            typer.echo(f["patch"], nl=False)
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
    abort: bool = typer.Option(False, "--abort"),
    resume: bool = typer.Option(False, "--continue"),
    preview: bool = typer.Option(False, "--preview", help="Inspect active pending mesh merge."),
    accept_auto: bool = typer.Option(
        False, "--accept-auto", help="Approve and apply a validated mesh merge candidate."
    ),
    candidate: str | None = typer.Option(
        None, "--candidate", help="Full immutable candidate ID to approve."
    ),
    export_inputs: Path | None = typer.Option(
        None, "--export-inputs", help="Export merged generation inputs to an empty directory."
    ),
    regenerate: bool = typer.Option(
        False, "--regenerate", help="Run optional mesh-only regeneration for a pending group."
    ),
    group: str | None = typer.Option(
        None, "--group", help="Target polyMesh group path for export or regeneration."
    ),
    recipe: str | None = typer.Option(
        None, "--recipe", help="Approved mesh generation recipe profile."
    ),
    ff_only: bool = typer.Option(False, "--ff-only"),
    no_ff: bool = typer.Option(False, "--no-ff"),
    squash: bool = typer.Option(False, "--squash"),
    branch_name: str | None = typer.Argument(None, help="Branch or revision to merge into HEAD."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Merge text, structured configs, CAD, and grouped OpenFOAM meshes."""
    from .mesh_merge_render import render_mesh_merge, run_accept_auto, run_regenerate, select_group

    modes = sum((abort, resume, preview, accept_auto, export_inputs is not None, regenerate, bool(branch_name)))
    strat_count = sum((ff_only, no_ff, squash))
    if modes != 1:
        raise typer.BadParameter(
            "Choose exactly one of a revision, --preview, --accept-auto, --export-inputs, --regenerate, --continue, or --abort."
        )
    if strat_count > 1 or (strat_count > 0 and not branch_name):
        raise typer.BadParameter("Merge strategy flags require a branch or revision argument.")
    if candidate is not None and not accept_auto:
        raise typer.BadParameter("--candidate requires --accept-auto.")
    if group is not None and not (export_inputs is not None or regenerate):
        raise typer.BadParameter("--group requires --export-inputs or --regenerate.")
    if recipe is not None and not regenerate:
        raise typer.BadParameter("--recipe requires --regenerate.")

    repo = _open_repo()
    if preview:
        pending = repo.pending_mesh_merge()
        if pending is None:
            if as_json:
                _emit_json({"schema_version": 2, "pending": False, "mesh_merge": None})
                return
            err_console.print("[red]error:[/red] no pending mesh merge in progress")
            raise typer.Exit(1)
        if as_json:
            pages = {
                item["path"]: repo.mesh_merge_regions(item["path"], limit=100)
                for item in pending["groups"] if item["region_count"]
            }
            _emit_json({"schema_version": 2, "pending": True, "mesh_merge": pending, "regions": pages})
            return
        render_mesh_merge(repo, pending)
        return
    if accept_auto:
        run_accept_auto(repo, candidate, as_json=as_json)
        return
    if export_inputs is not None:
        pending = repo.pending_mesh_merge()
        if pending is None:
            err_console.print("[red]error:[/red] no pending mesh merge to export")
            raise typer.Exit(1)
        selected = select_group(pending, group)
        exported = repo.export_mesh_inputs(selected["path"], export_inputs)
        if as_json:
            _emit_json(exported)
            return
        console.print(
            f"Exported {len(exported['exported_files'])} input(s) for [bold]{exported['group_key']}[/bold] "
            f"to [cyan]{exported['destination']}[/cyan]"
        )
        console.print(f"Manifest: {exported['manifest_path']}")
        return
    if regenerate:
        run_regenerate(repo, group, recipe, as_json=as_json)
        return

    strategy = "ff-only" if ff_only else "no-ff" if no_ff else "squash" if squash else "default"
    rep = (
        repo.finish_merge_v2(abort=True)
        if abort
        else repo.finish_merge_v2(abort=False)
        if resume
        else repo.merge_v2(branch_name, strategy=strategy)
    )
    if as_json:
        _emit_json(rep)
    elif rep["status"] == "conflict" or rep.get("pending"):
        if rep.get("mesh_merge"):
            render_mesh_merge(repo, rep["mesh_merge"])
        ordinary = [c for c in rep["conflicts"] if c["kind"] != "binary:mesh.openfoam"]
        if ordinary:
            console.print("[bold red]Merge paused with conflicts:[/bold red]")
            for c in ordinary:
                console.print(f"  {c['path']} ({c['kind']})")
            console.print(
                "Resolve with --ours, --theirs or --manual, then run `talos merge --continue`."
            )
        raise typer.Exit(1)
    else:
        snap = rep["snapshot_id"][:12] if rep["snapshot_id"] else ""
        console.print(f"Merge status: [bold green]{rep['status']}[/bold green] {snap}")


@app.command()
def resolve(
    path: str = typer.Argument(..., help="Conflicted path or polyMesh group directory to resolve."),
    manual: bool = typer.Option(False, "--manual"),
    as_json: bool = typer.Option(False, "--json"),
    ours: bool = typer.Option(False, "--ours", help="Keep current branch version."),
    theirs: bool = typer.Option(False, "--theirs", help="Take incoming branch version."),
    base: bool = typer.Option(False, "--base", help="Keep common base values for a mesh region or group."),
    region: str | None = typer.Option(None, "--region", help="Stable mesh region ID to resolve."),
    whole_mesh: bool = typer.Option(
        False, "--whole-mesh", help="Explicitly choose one entire side for a polyMesh group."
    ),
    from_dir: Path | None = typer.Option(
        None, "--from-dir", help="Adopt a validated replacement polyMesh directory."
    ),
) -> None:
    """Resolve a file conflict or a pending grouped OpenFOAM polyMesh conflict."""
    from .mesh_merge_render import run_mesh_resolve

    repo = _open_repo()
    if run_mesh_resolve(
        repo,
        path,
        ours=ours,
        theirs=theirs,
        base=base,
        manual=manual,
        region=region,
        whole_mesh=whole_mesh,
        from_dir=from_dir,
        as_json=as_json,
    ):
        return
    if sum((ours, theirs, manual)) != 1:
        err_console.print("[red]error:[/red] specify exactly one of --ours, --theirs or --manual")
        raise typer.Exit(2)
    side = "manual" if manual else "ours" if ours else "theirs"
    repo.resolve(path, side)
    if as_json:
        return _emit_json({"resolved": path, "side": side})
    console.print(f"Resolved [bold]{path}[/bold] keeping [cyan]{side}[/cyan]")
