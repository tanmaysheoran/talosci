from __future__ import annotations

from typing import Any

import typer

from .application import _emit_json, _open_repo, app


def _text(value: Any) -> str:
    if isinstance(value, dict) and value.keys() == {"total", "items"}:
        shown = ", ".join(value["items"][:8])
        hidden = value["total"] - len(value["items"][:8])
        value = f"{value['total']} ({shown})" if shown else str(value["total"])
        return f"{value[:-1]}, and {hidden} more)" if shown and hidden else value
    if isinstance(value, dict):
        return ", ".join(f"{key}={_text(item)}" for key, item in list(value.items())[:8])
    if isinstance(value, list):
        items = ", ".join(_text(item) for item in value[:8])
        return f"{items}, and {len(value) - 8} more" if len(value) > 8 else items
    if isinstance(value, bool):
        return "yes" if value else "no"
    return str(value)


def _render(report: dict[str, Any]) -> None:
    typer.echo(f"{report['path']} at {report['snapshot'][:12]}")
    name = report["format_id"] or ", ".join(report["candidates"]) or "unknown"
    typer.echo(f"Format:     {name} ({report['confidence']})")
    typer.echo(f"Status:     {report['status']}")
    typer.echo(f"Stored as:  {report['artifact_kind']}, {report['size_bytes']} bytes")
    if report["format_version"]:
        typer.echo(f"Version:    {report['format_version']}")
    if report["units"]["length"]:
        typer.echo(f"Length:     {report['units']['length']}")
    facts = {
        key: value for key, value in report["metadata"].items() if value not in (None, "", [], {})
    }
    if facts:
        typer.echo("Metadata:")
        for key, value in facts.items():
            typer.echo(f"  {key}: {_text(value)}")
    if report["references"]:
        typer.echo("References:")
        for item in report["references"]:
            reason = f" ({item['reason']})" if item["reason"] else ""
            typer.echo(f"  {item['state']}: {item['name']} [{item['role']}]{reason}")
    if report["warnings"]:
        typer.echo("Warnings:")
        for warning in report["warnings"]:
            typer.echo(f"  {warning['code']}: {warning['message']}")


@app.command("inspect")
def inspect(
    path: str = typer.Argument(..., help="Path of a file stored in the snapshot."),
    rev: str = typer.Option("HEAD", "--rev", help="Branch, tag or snapshot to read."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Identify an engineering file in a snapshot and show its verified metadata."""
    from talos_ci.formats import inspect_format

    report = inspect_format(_open_repo(), path, rev)
    if as_json:
        _emit_json(report)
    else:
        _render(report)
