from __future__ import annotations

import re
import sys
from pathlib import Path

import typer

from talos_ci.timestamps import TimeZoneView, format_timestamp

from .application import _emit_json, _open_repo, app


def select_hunks(repo, path: str, split: bool = False) -> tuple[list[str], bool]:
    hunks = repo.hunks(path, split=split)
    selected: list[str] = []
    quit_all = False
    i = 0
    while i < len(hunks):
        hunk = hunks[i]
        typer.echo(hunk["patch"], nl=False)
        choice = typer.prompt("Stage this hunk? [y,n,s,a,d,q]", default="n").lower()
        if choice == "s":
            if not split:
                if selected:
                    repo.stage_hunks(path, selected, split=False)
                extra, quit_all = select_hunks(repo, path, True)
                return selected + extra, quit_all
            typer.echo("Cannot split this hunk further.")
            continue
        if choice == "q":
            quit_all = True
            break
        if choice == "d":
            break
        if choice == "a":
            selected.extend(h["id"] for h in hunks[i:])
            break
        if choice == "y":
            selected.append(hunk["id"])
        elif choice != "n":
            raise typer.BadParameter("Choose y, n, s (split), a (all), d (none remaining) or q.")
        i += 1
    repo.stage_hunks(path, selected, split=split)
    return selected, quit_all


@app.command()
def unstage(
    paths: list[str] = typer.Argument(None),
    all_paths: bool = typer.Option(False, "--all"),
    as_json: bool = typer.Option(False, "--json"),
):
    """Remove paths from staging while keeping files on disk."""
    if bool(paths) == all_paths:
        raise typer.BadParameter("Specify paths or --all.")
    _open_repo().unstage(paths)
    if as_json:
        _emit_json({"unstaged": paths or "all"})


@app.command()
def restore(
    paths: list[str],
    source: str | None = typer.Option(None, "--source"),
    staged: bool = typer.Option(False, "--staged"),
    as_json: bool = typer.Option(False, "--json"),
):
    """Restore selected files from the index or a historical snapshot."""
    _open_repo().restore(paths, source=source, staged=staged)
    if as_json:
        _emit_json({"restored": paths})


@app.command()
def reset(
    rev: str = typer.Argument("HEAD"),
    soft: bool = typer.Option(False, "--soft"),
    mixed: bool = typer.Option(False, "--mixed"),
    hard: bool = typer.Option(False, "--hard"),
    as_json: bool = typer.Option(False, "--json"),
):
    """Move HEAD. A hard reset preserves discarded tracked edits in recovery history."""
    if sum((soft, mixed, hard)) > 1:
        raise typer.BadParameter("Choose one reset mode.")
    target = _open_repo().reset(rev, "soft" if soft else "hard" if hard else "mixed")
    _emit_json({"snapshot_id": target}) if as_json else typer.echo(target)


@app.command()
def rm(
    path: str,
    cached: bool = typer.Option(False, "--cached"),
    as_json: bool = typer.Option(False, "--json"),
):
    """Stage removal of a file, optionally keeping the local copy."""
    _open_repo().rm(path, cached=cached)
    if as_json:
        _emit_json({"removed": path})


@app.command()
def mv(path: str, destination: str, as_json: bool = typer.Option(False, "--json")):
    """Move a tracked file and stage both paths."""
    _open_repo().mv(path, destination)
    if as_json:
        _emit_json({"from": path, "to": destination})


@app.command()
def show(
    target: str = typer.Argument("HEAD"),
    out: Path | None = typer.Option(None, "--out"),
    time: TimeZoneView = typer.Option(
        TimeZoneView.LOCAL,
        "--time",
        help="Show the time in your zone, in UTC or as the author recorded it.",
    ),
    as_json: bool = typer.Option(False, "--json"),
):
    """Inspect a snapshot or export REV:PATH byte for byte."""
    repo = _open_repo()
    rev, _, path = target.partition(":")
    if not path:
        if out is not None:
            raise typer.BadParameter("--out requires REV:PATH.")
        data = repo.get_snapshot(rev)
        if as_json:
            _emit_json(data)
        else:
            snap = data["snapshot"]
            typer.echo(f"snapshot {data['id']}")
            typer.echo(f"Author: {snap['author']}")
            typer.echo(f"Date:   {format_timestamp(snap['timestamp'], time)}\n")
            typer.echo(f"    {snap['message']}")
        return
    data = repo.read_snapshot_file(rev, path)
    if out:
        with out.open("xb") as stream:
            stream.write(data)
    if as_json:
        _emit_json({"revision": repo.resolve_rev(rev), "path": path, "size_bytes": len(data)})
    elif not out:
        if sys.stdout.isatty():
            if b"\0" in data or any(ch < 32 and ch not in (9, 10, 13) for ch in data):
                raise typer.BadParameter("Use --out for binary artifacts.")
            try:
                data.decode("utf8")
            except UnicodeDecodeError as exc:
                raise typer.BadParameter("Use --out for binary artifacts.") from exc
        sys.stdout.buffer.write(data)


@app.command()
def stash(
    action: str = typer.Argument("push"),
    ref: str = typer.Argument("stash@{0}"),
    message: str = typer.Option("", "-m", "--message"),
    untracked: bool = typer.Option(False, "-u", "--include-untracked"),
    index: bool = typer.Option(False, "--index"),
    as_json: bool = typer.Option(False, "--json"),
):
    """Save, inspect, apply or drop private workspace changes."""
    repo = _open_repo()
    match = re.fullmatch(r"stash@\{(\d+)\}", ref)
    if not match:
        raise typer.BadParameter("Specify stash@{n}.")
    n = int(match[1])
    match action:
        case "push":
            repo.stash_push(message, untracked=untracked)
        case "list":
            pass
        case "show":
            pass
        case "apply" | "pop":
            repo.stash_apply(n, index=index, pop=action == "pop")
        case "drop":
            repo.stash_drop(n)
        case "clear":
            repo.stash_clear()
        case _:
            raise typer.BadParameter("Choose push, list, show, apply, pop, drop or clear.")
    result = repo.stash_show(n) if action == "show" else repo.stash_list()
    if as_json:
        _emit_json(result)
        return
    if action == "show":
        stat = result.get("stat") or {}
        typer.echo(
            f"{stat.get('files', len(result['files']))} file(s) changed, "
            f"+{stat.get('insertions', 0)} -{stat.get('deletions', 0)}"
        )
        for item in result["files"]:
            typer.echo(f"{item['status']:8} {item['path']}")
            if item.get("patch"):
                typer.echo(item["patch"], nl=False)
    else:
        for i, entry in enumerate(result):
            msg = f": {entry['message']}" if entry["message"] else ""
            typer.echo(f"stash@{{{i}}}: {entry['base'][:12]}{msg}")
