from __future__ import annotations

from pathlib import Path

import typer
from rich.markup import escape
from rich.table import Table

from .application import _emit_json, _open_repo, _require_cli_extra, app, console, err_console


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
            for ck in (
                "fsae_autocross",
                "fsae_skidpad",
                "fsae_accel_75m",
                "monza",
                "spa",
                "monaco",
            ):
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
    out: Path | None = typer.Option(
        None, "--out", "-o", help="Write report to file instead of stdout."
    ),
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
    if want_html:
        content = generate_fsae_design_html(repo, base_ref, head_ref)
    else:
        content = generate_review_report(
            repo,
            base_ref,
            head_ref,
            format="fsae_design" if eff_fmt == "fsae_design" else "markdown",
        )
    if out is not None:
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(content)
        console.print(f"Wrote engineering report -> [bold]{out}[/bold]")
    else:
        typer.echo(content)


