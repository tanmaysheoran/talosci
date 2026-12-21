from __future__ import annotations

import typer

from .application import _emit_json, _open_repo, app


@app.command()
def branch(
    name: str | None = typer.Argument(None),
    start: str | None = typer.Argument(None),
    delete: str | None = typer.Option(None, "-d", "--delete"),
    force_delete: str | None = typer.Option(None, "-D"),
    rename: bool = typer.Option(False, "-m", "--move"),
    remote: bool = typer.Option(False, "-r", "--remotes"),
    all_refs: bool = typer.Option(False, "-a", "--all"),
    verbose: bool = typer.Option(False, "-vv", "--verbose"),
    upstream: str | None = typer.Option(None, "--set-upstream-to"),
    unset: bool = typer.Option(False, "--unset-upstream"),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """List, rename, track, create or safely delete branches."""
    repo = _open_repo()
    if sum(map(bool, (delete, force_delete, rename, remote, all_refs, upstream, unset))) > 1:
        raise typer.BadParameter("Choose one branch operation.")
    if delete or force_delete:
        if name or start:
            raise typer.BadParameter("Specify just one branch to delete.")
        repo.branch_delete(delete or force_delete, force=bool(force_delete))
        result = {"deleted": delete or force_delete}
    elif rename:
        if not name:
            raise typer.BadParameter("Specify the new branch name.")
        old, new = (name, start) if start else (repo.current_branch(), name)
        result = {"branch": new, "target": repo.branch_rename(old, new)}
    elif upstream or unset:
        current = name or repo.current_branch()
        if not current:
            raise typer.BadParameter("Specify a local branch.")
        if unset:
            repo.branch_unset_upstream(current)
        else:
            alias, _, target = upstream.partition("/")
            repo.branch_set_upstream(current, alias, target)
        result = {"branch": current, "upstream": repo.branch_upstream(current)}
    elif name:
        result = {"branch": name, "target": repo.branch_create(name, start)}
    else:
        branches = [] if remote else repo.branches()
        if verbose:
            for item in branches:
                item["tracking"] = repo.branch_tracking(item["name"])
        if remote or all_refs:
            branches.extend(repo.remote_branches())
        if as_json:
            return _emit_json(branches)
        for item in branches:
            tracking = item.get("tracking")
            detail = ""
            if tracking:
                up = tracking["upstream"]
                ref = f"{up['remote']}/{up['branch']}"
                if tracking["upstream_missing"]:
                    detail = f"[{ref}: gone]"
                else:
                    parts = []
                    if tracking["ahead"]:
                        parts.append(f"ahead {tracking['ahead']}")
                    if tracking["behind"]:
                        parts.append(f"behind {tracking['behind']}")
                    suffix = f": {', '.join(parts)}" if parts else ""
                    detail = f"[{ref}{suffix}]"
            typer.echo(
                f"{'*' if item['is_current'] else ' '} {item['name']}  {item['target'][:12]}"
                + (f" {detail}" if detail else "")
            )
        return
    _emit_json(result) if as_json else typer.echo(result)


@app.command()
def switch(
    name: str,
    create: bool = typer.Option(False, "-c", "--create"),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Switch the workspace to a local branch."""
    repo = _open_repo()
    if create:
        repo.branch_create(name)
    elif not repo.get_ref(f"refs/heads/{name}"):
        raise typer.BadParameter("Unknown branch.")
    target = repo.checkout(name)
    _emit_json({"branch": name, "target": target}) if as_json else typer.echo(name)


@app.command()
def reflog(
    reference: str | None = typer.Argument(None),
    all_refs: bool = typer.Option(False, "--all"),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Inspect recorded reference movements, newest first."""
    entries = _open_repo().reflog(reference, all=all_refs)
    if as_json:
        return _emit_json(entries)
    for i, entry in enumerate(entries):
        label = entry["reference"] if all_refs else f"{reference or 'HEAD'}@{{{i}}}"
        tip = entry["new_snapshot"] or entry["old_snapshot"] or ""
        typer.echo(f"{tip[:12]} {label} {entry['operation']} {entry['actor']} {entry['reason']}")


@app.command()
def tag(
    name: str | None = typer.Argument(None),
    revision: str | None = typer.Argument(None),
    annotate: bool = typer.Option(False, "-a", "--annotate"),
    message: str | None = typer.Option(None, "-m", "--message"),
    delete: str | None = typer.Option(None, "-d", "--delete"),
    listing: bool = typer.Option(False, "--list"),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Create, list or remove immutable release names."""
    repo = _open_repo()
    if delete:
        if name or listing:
            raise typer.BadParameter("Choose one tag operation.")
        repo.tag_delete(delete)
        result = {"deleted": delete}
    elif name and not listing:
        if annotate and not message:
            raise typer.BadParameter("Annotated tags require -m MESSAGE.")
        result = {"name": name, "target": repo.tag_create(name, revision, message)}
    else:
        result = repo.tag_list()
        if not as_json:
            for item in result:
                typer.echo(item["name"])
            return
    _emit_json(result) if as_json else typer.echo(result)
