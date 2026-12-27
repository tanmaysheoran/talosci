from __future__ import annotations

import re
from pathlib import Path
from typing import TYPE_CHECKING, Any

import typer
from rich.markup import escape
from rich.table import Table

from .application import _emit_json, _open_repo, _require_cli_extra, app, console, err_console

if TYPE_CHECKING:
    from talos_ci.pipeline.gates import GateEvalResult


def _metric_summary(stage: str, metrics: dict[str, Any], gates: list[GateEvalResult]) -> str:
    expressions = " ".join(gate.expression for gate in gates if gate.stage == stage)
    gated = re.findall(r"\b(?:metrics|delta|baseline)\.(\w+)", expressions)
    scalars = {k: v for k, v in metrics.items() if isinstance(v, (bool, int, float, str))}
    names = [name for name in dict.fromkeys([*gated, *scalars]) if name in scalars]
    return ", ".join(
        f"{name}={scalars[name]:.4g}" if isinstance(scalars[name], float) else f"{name}={scalars[name]}"
        for name in names[:6]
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
        summary = _metric_summary(s.stage, s.metrics, report.gates)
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
        help="Report format: 'markdown', or one from a plugin such as 'fsae_design' (aero extra).",
    ),
    fsae_design: bool = typer.Option(
        False,
        "--fsae-design",
        help="Shortcut for --format fsae_design (Formula Student Design Event justification).",
    ),
    as_html: bool = typer.Option(
        False,
        "--html",
        help="Emit a printable FSAE Design Event HTML pack (aero extra). Also used for .html or .htm output.",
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
    from talos_ci.report.builder import report_formats

    eff_fmt = "fsae_design" if fsae_design else fmt
    formats = sorted({"fsae_design", *report_formats()})
    if eff_fmt not in formats:
        choices = " or ".join(f"'{name}'" for name in formats)
        err_console.print(
            f"[red]error:[/red] unknown format '{escape(eff_fmt)}' (use {choices})"
        )
        raise typer.Exit(2)

    want_html = as_html or (out is not None and out.suffix.lower() in (".html", ".htm"))
    repo = _open_repo(repo_path)
    if want_html:
        content = generate_fsae_design_html(repo, base_ref, head_ref)
    else:
        content = generate_review_report(repo, base_ref, head_ref, format=eff_fmt)
    if out is not None:
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(content)
        console.print(f"Wrote engineering report -> [bold]{out}[/bold]")
    else:
        typer.echo(content)


