from __future__ import annotations

from pathlib import Path

import typer

from .application import _emit_json, _open_repo, app

worktrees = typer.Typer(
    help="Manage linked worktrees that share repository storage.", no_args_is_help=True
)
sparse = typer.Typer(
    help="Select tracked paths to materialize in this worktree.", no_args_is_help=True
)
app.add_typer(worktrees, name="worktree")
app.add_typer(sparse, name="sparse-checkout")


@worktrees.command("list")
def worktree_list(as_json: bool = typer.Option(False, "--json")) -> None:
    """Show registered paths, branches and snapshot IDs."""
    rows = _open_repo().worktree_list()
    if as_json:
        _emit_json(rows)
    else:
        for row in rows:
            typer.echo(
                f"{row['root']}\t{row['snapshot_id'] or '(unborn)'}\t{row['branch'] or '(detached)'}"
            )


@worktrees.command("add")
def worktree_add(
    path: Path,
    revision: str = typer.Argument(
        "HEAD", help="Local branch or detached snapshot (default HEAD detached)."
    ),
    detached: bool = typer.Option(False, "--detach"),
    lazy: bool = typer.Option(False, "--lazy"),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Create a linked checkout in an empty directory outside the repository."""
    row = _open_repo().worktree_add(path, revision, detached=detached, lazy=lazy)
    _emit_json(row) if as_json else typer.echo(f"Created worktree {row['root']}")


@worktrees.command("remove")
def worktree_remove(path: Path) -> None:
    """Unregister a clean linked worktree, leaving its files in place."""
    _open_repo().worktree_remove(path)


@sparse.command("list")
def sparse_list(as_json: bool = typer.Option(False, "--json")) -> None:
    """List inclusion patterns (empty means the entire tree)."""
    patterns = _open_repo().sparse_patterns()
    if as_json:
        _emit_json(patterns)
    else:
        for pattern in patterns:
            typer.echo(pattern)


@sparse.command("set")
def sparse_set(
    patterns: list[str] = typer.Argument(
        ..., help="Repository-relative files, directories or glob patterns."
    ),
) -> None:
    """Replace the inclusion patterns and update the current clean worktree."""
    _open_repo().set_sparse_patterns(patterns)


@sparse.command("disable")
def sparse_disable() -> None:
    """Remove the sparse filter and materialize currently excluded artifacts."""
    _open_repo().set_sparse_patterns([])


@app.command()
def blame(
    path: str,
    revision: str = typer.Option("HEAD", "--rev"),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Attribute the artifact at PATH to the snapshot that introduced its revision."""
    row = _open_repo().artifact_blame(path, revision)
    if as_json:
        _emit_json(row)
    else:
        typer.echo(f"{row['snapshot_id']} {row['author']} {row['path']}")


@app.command("parameter-history")
def parameter_history(
    path: str,
    key: str = typer.Argument(..., help="Dotted key or JSON Pointer."),
    revision: str = typer.Option(
        "HEAD", "--rev", help="Tip revision or first-parent BASE..TIP range."
    ),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Trace changes to a JSON/YAML parameter and identify the snapshot actor."""
    rows = _open_repo().parameter_history(path, key, revision)
    if as_json:
        _emit_json(rows)
    else:
        for row in rows:
            old = repr(row["old_value"]) if row["old_present"] else "(missing)"
            new = repr(row["new_value"]) if row["new_present"] else "(missing)"
            typer.echo(
                f"{row['snapshot_id']} {row['author']} {row['path']}:{row['key']}: {old} → {new}"
            )


@app.command("grep")
def historical_search(
    needle: str,
    revision: str = typer.Argument("HEAD", help="Snapshot or BASE..TIP revision range."),
    path: str | None = typer.Option(None, "--path", help="Restrict to a file or directory."),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Find literal text in stored snapshots without changing the worktree."""
    rows = _open_repo().historical_search(needle, revision, path)
    if as_json:
        _emit_json(rows)
    else:
        for row in rows:
            typer.echo(f"{row['snapshot_id']}:{row['path']}:{row['line_number']}:{row['line']}")
    if not rows:
        raise typer.Exit(1)
