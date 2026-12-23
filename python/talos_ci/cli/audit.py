from __future__ import annotations

from pathlib import Path

import typer

from .application import _emit_json, _open_repo, app, audit_app, console, err_console


@app.command()
def lineage(
    target: str = typer.Argument(..., help="Artifact path or BLAKE3 hash."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Trace backward and forward provenance through the Derivation DAG."""
    repo = _open_repo()
    rep = repo.lineage(target)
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
    prune: str | None = typer.Option(None, "--prune", help="Use now to bypass recovery retention."),
    yes: bool = typer.Option(False, "--yes", help="Confirm immediate pruning."),
    dry_run: bool = typer.Option(
        False, "--dry-run", help="Preview reclaimable data without deleting."
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Collect unreachable objects outside the recovery window."""
    repo = _open_repo()
    if prune not in (None, "now"):
        raise typer.BadParameter("Use --prune=now")
    if prune and not dry_run and not yes:
        yes = typer.confirm("Permanently prune unexpired recovery data?", abort=True)
    rep = repo.gc(dry_run=dry_run, prune_now=bool(prune), confirmed=yes)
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
    from rich.table import Table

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


