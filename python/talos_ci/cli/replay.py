from __future__ import annotations

import os

import typer

from .application import _emit_json, _open_repo, app, console


def edit_plan(repo, upstream: str, branch: str | None) -> list[dict]:
    import click

    plan = repo.rebase_plan(upstream, branch or "HEAD")
    lines = []
    for step in plan:
        rev = step["revision"]
        message = repo.get_snapshot(rev)["snapshot"]["message"].partition("\n")[0]
        lines.append(f"pick {rev} {message}")
    lines.append("# pick, reword, edit, squash, fixup, drop. Keep each revision once.")
    editor = repo.config_get("core.editor") or os.getenv("VISUAL") or os.getenv("EDITOR")
    edited = click.edit("\n".join(lines) + "\n", editor=editor, require_save=False)
    if edited is None:
        raise typer.Abort()
    result = []
    for line in edited.splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        action, revision, *rest = line.split(maxsplit=2)
        step = {"action": action, "revision": repo.resolve_rev(revision)}
        if action == "reword":
            step["message"] = rest[0] if rest else ""
        result.append(step)
    return result


def run(kind, rev, resume, skip, abort, as_json, **options):
    repo = _open_repo()
    if sum((bool(rev), resume, skip, abort)) != 1:
        raise typer.BadParameter("Specify a revision or one of --continue, --skip and --abort.")
    if not rev:
        result = repo.resume(kind, "abort" if abort else "skip" if skip else "continue")
    elif kind == "rebase":
        if options.pop("interactive"):
            options["steps"] = edit_plan(repo, rev, options.get("branch"))
        result = repo.rebase(rev, **options)
    else:
        method = repo.revert if kind == "revert" else repo.cherry_pick
        result = method(rev, **options)
    _emit_json(result) if as_json else console.print(result)
    if result["status"] == "conflict":
        raise typer.Exit(1)


@app.command()
def rebase(
    upstream: str | None = typer.Argument(None),
    branch: str | None = typer.Argument(None),
    onto: str | None = typer.Option(None, "--onto"),
    interactive: bool = typer.Option(False, "-i", "--interactive"),
    resume: bool = typer.Option(False, "--continue"),
    skip: bool = typer.Option(False, "--skip"),
    abort: bool = typer.Option(False, "--abort"),
    as_json: bool = typer.Option(False, "--json"),
):
    """Replay linear history onto a new base, optionally editing the instruction list."""
    run(
        "rebase",
        upstream,
        resume,
        skip,
        abort,
        as_json,
        onto=onto,
        interactive=interactive,
        branch=branch,
    )


@app.command("cherry-pick", help="Apply a snapshot or a linear A..B range.")
@app.command("revert", help="Apply the inverse of a snapshot.")
def replay(
    ctx: typer.Context,
    rev: str | None = typer.Argument(None),
    no_commit: bool = typer.Option(False, "--no-commit"),
    mainline: int | None = typer.Option(None, "-m", "--mainline", min=1),
    resume: bool = typer.Option(False, "--continue"),
    skip: bool = typer.Option(False, "--skip"),
    abort: bool = typer.Option(False, "--abort"),
    as_json: bool = typer.Option(False, "--json"),
):
    run(ctx.info_name, rev, resume, skip, abort, as_json, no_commit=no_commit, mainline=mainline)
