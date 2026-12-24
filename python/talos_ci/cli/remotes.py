from __future__ import annotations

from pathlib import Path

import typer

from .application import _emit_json, _open_repo, app, console, err_console, remote_app


@remote_app.command("add")
def remote_add(
    name: str = typer.Argument(..., help="Remote alias (e.g. origin)."),
    url: str = typer.Argument(..., help="Remote URL (filesystem, HTTPS, SSH or S3)."),
    endpoint: str | None = typer.Option(
        None, "--endpoint", help="Custom S3 endpoint URL (for MinIO or Cloudflare R2)."
    ),
    region: str | None = typer.Option(None, "--region", help="S3 region (default: auto)."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Register a CAS remote in `.talos/config.toml`."""
    repo = _open_repo(repo_path)
    spec = repo.remote_add(name, url, endpoint=endpoint, region=region)
    console.print(f"Added remote [bold cyan]{name}[/bold cyan] -> {spec['url']}")


@remote_app.command("list")
def remote_list(
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """List configured CAS remotes."""
    repo = _open_repo(repo_path)
    remotes = repo.remote_list()
    if as_json:
        _emit_json(remotes)
        return
    if not remotes:
        console.print("No remotes configured.")
        return
    for name, spec in remotes.items():
        ep = f" (endpoint={spec['endpoint']})" if spec.get("endpoint") else ""
        console.print(f"  [bold cyan]{name}[/bold cyan]  {spec['url']}{ep}")


@remote_app.command("remove")
def remote_remove(
    name: str = typer.Argument(..., help="Remote alias to remove."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Remove a configured remote."""
    repo = _open_repo(repo_path)
    if repo.remote_remove(name):
        console.print(f"Removed remote [bold]{name}[/bold]")
    else:
        err_console.print(f"[red]error:[/red] unknown remote '{name}'")
        raise typer.Exit(1)


def _run_remote(branch: str | None, fn):
    from talos_ci.remote.http import RemoteHttpError, format_push_error

    try:
        return fn()
    except RemoteHttpError as exc:
        err_console.print(f"[red]error:[/red] {format_push_error(exc, branch=branch)}")
        raise typer.Exit(1) from exc
    except (RuntimeError, ValueError, OSError) as exc:
        err_console.print(f"[red]error:[/red] {exc}")
        raise typer.Exit(1) from exc


@app.command()
def push(
    upstream: bool = typer.Option(False, "-u", "--set-upstream"),
    lease: bool = typer.Option(
        False,
        "--force-with-lease",
        help="Require the last fetched tip, or use --force-with-lease=branch:snapshot.",
    ),
    expected_lease: str | None = typer.Option(None, "--expected-lease", hidden=True),
    tags: bool = typer.Option(False, "--tags", help="Publish all local tags without moving branches."),
    remote: str | None = typer.Argument(
        None, help="Configured remote name or a Talos HTTP repo URL."
    ),
    branch: str | None = typer.Argument(None, help="Branch to push (defaults to current branch)."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Push verified history. HTTPS uses TALOS_TRANSFER_MODE=auto (default), legacy or batch."""
    from talos_ci.remote import push_remote

    repo = _open_repo(repo_path)
    target_branch = branch or repo.current_branch() or "main"
    if tags and (lease or expected_lease or upstream):
        raise typer.BadParameter("Tag publication cannot update branch settings or leases.")
    rep = _run_remote(
        target_branch,
        lambda: push_remote(
            repo, remote, branch=branch, force_with_lease=expected_lease or lease, tags=tags
        ),
    )
    if upstream:
        repo.branch_set_upstream(target_branch, rep["remote"], rep["branch"])
    if tags:
        if as_json:
            _emit_json(rep)
        else:
            pushed = ", ".join(item["branch"] for item in rep["tags"]) or "none"
            console.print(f"Pushed tags to [bold cyan]{rep['remote']}[/bold cyan]: {pushed}")
        return
    if as_json:
        _emit_json(rep)
        return
    console.print(
        f"Pushed [bold cyan]{rep['branch']}[/bold cyan] ({rep['snapshot_id'][:12]}) -> {rep['remote']} | "
        f"chunks: {rep['chunks_transferred']} sent / {rep['chunks_skipped']} deduped | "
        f"transferred {rep['bytes_transferred'] / 1024:.1f} KiB "
        f"(saved {rep['bytes_deduplicated'] / 1024:.1f} KiB)"
    )


@app.command()
def pull(
    remote: str | None = typer.Argument(
        None, help="Configured remote name or a Talos HTTP repo URL."
    ),
    branch: str | None = typer.Argument(None, help="Branch to pull (defaults to current branch)."),
    lazy: bool = typer.Option(
        False, "--lazy", help="Defer downloading lazy-flagged artifact chunks."
    ),
    merge: bool = typer.Option(
        False, "--merge", help="Automatically 3-way merge if histories have diverged."
    ),
    force: bool = typer.Option(
        False, "--force", help="Allow fast-forward checkout over uncommitted changes."
    ),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
    repo_path: Path | None = typer.Option(None, "--repo", help="Path to Talos repository."),
) -> None:
    """Fetch and integrate a branch. HTTPS uses TALOS_TRANSFER_MODE=auto (default), legacy or batch."""
    from talos_ci.remote import pull_remote

    repo = _open_repo(repo_path)
    rep = _run_remote(
        branch,
        lambda: pull_remote(repo, remote, branch=branch, lazy=lazy, force=force, merge=merge),
    )
    if as_json:
        _emit_json(rep)
        return
    status_tag = f" [{rep['status']}]" if rep.get("status") else ""
    console.print(
        f"Pulled [bold cyan]{rep['branch']}[/bold cyan] ({rep['snapshot_id'][:12]}){status_tag} <- {rep['remote']} | "
        f"chunks: {rep['chunks_transferred']} fetched / {rep['chunks_skipped']} cached / "
        f"{rep['lazy_chunks_deferred']} lazy deferred"
    )


@app.command()
def clone(
    source_url: str = typer.Argument(..., help="Remote URL (filesystem, SSH, S3, or Talos HTTP)."),
    dest: Path | None = typer.Argument(
        None, help="Destination directory (defaults to repository name)."
    ),
    branch: str | None = typer.Option(
        None,
        "--branch",
        "-b",
        help="Branch to check out (defaults to server default branch or main).",
    ),
    lazy: bool = typer.Option(
        False, "--lazy", help="Perform lazy clone (defer heavy artifact chunks)."
    ),
    depth: int | None = typer.Option(
        None,
        "--depth",
        min=1,
        help="Limit parent history on filesystem, SSH or opted-in HTTPS remotes.",
    ),
    filter_spec: str | None = typer.Option(
        None,
        "--filter",
        help="Use blob:none to defer payloads on filesystem, SSH or opted-in HTTPS remotes.",
    ),
    endpoint: str | None = typer.Option(None, "--endpoint", help="Custom S3 endpoint URL."),
    region: str | None = typer.Option(None, "--region", help="S3 region."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Clone from filesystem, SSH, S3 or Talos HTTP.

    HTTPS uses TALOS_TRANSFER_MODE=auto (default), legacy or batch.
    Subsets require auto or batch and server subset-v1 support."""
    from talos_ci.remote import clone_remote
    from talos_ci.remote.sync import default_clone_dest

    if filter_spec not in {None, "blob:none"}:
        raise typer.BadParameter("the supported filter is blob:none")
    if depth is not None or filter_spec:
        import json

        from talos_ci._native import NativeRepo

        if lazy or endpoint or region:
            raise typer.BadParameter(
                "--depth and --filter cannot be combined with --lazy or S3 options"
            )
        root = dest or default_clone_dest(source_url)
        if source_url.startswith(("http://", "https://")):
            from talos_ci.remote.subset import clone_subset_http

            rep = _run_remote(
                branch,
                lambda: clone_subset_http(source_url, root, branch, depth, bool(filter_spec)),
            )
        elif "://" in source_url and not source_url.startswith(("file://", "ssh://")):
            raise typer.BadParameter("selected history requires a filesystem, SSH or Talos HTTP remote")
        else:
            rep = _run_remote(
                branch,
                lambda: json.loads(
                    NativeRepo.clone_subset_json(
                        source_url, str(root), branch or "main", depth, bool(filter_spec)
                    )
                ),
            )
    else:
        cloned_repo, rep = _run_remote(
            branch,
            lambda: clone_remote(
                source_url, dest, branch=branch, lazy=lazy, endpoint=endpoint, region=region
            ),
        )
        root = cloned_repo.root
    if as_json:
        _emit_json(rep)
        return
    console.print(
        f"Cloned [bold]{source_url}[/bold] ({rep['branch']} @ {rep['snapshot_id'][:12]}) -> [bold]{root}[/bold]"
    )


@app.command()
def fetch(
    remote: str | None = typer.Argument(None),
    branch: str | None = typer.Argument(None),
    check_tip: bool = typer.Option(
        False,
        "--check-tip",
        help="Compare one named remote and branch with local tracking, without fetching or verifying content.",
    ),
    all_remotes: bool = typer.Option(False, "--all"),
    prune: bool = typer.Option(False, "--prune"),
    lazy: bool = typer.Option(False, "--lazy"),
    tags: bool = typer.Option(False, "--tags", help="Also fetch tags and their snapshots."),
    deepen: int | None = typer.Option(
        None, "--deepen", min=1, help="Extend previously fetched history by N generations."
    ),
    unshallow: bool = typer.Option(
        False, "--unshallow", help="Fetch complete ancestry of the recorded remote tip."
    ),
    as_json: bool = typer.Option(False, "--json"),
) -> None:
    """Download remote history without changing the current workspace.

    For HTTPS, set TALOS_TRANSFER_MODE to auto (default), legacy or batch.
    Deepening and unshallowing a hosted branch require subset-v1."""
    from talos_ci.remote import fetch_remote

    repo = _open_repo()
    if check_tip:
        if not remote or not branch or any([all_remotes, prune, lazy, tags, deepen, unshallow]):
            raise typer.BadParameter("use --check-tip REMOTE BRANCH without other fetch modes")
        from talos_ci.remote.unchanged import check_tip as observe

        observation = _run_remote(branch, lambda: observe(repo, remote, branch))
        if as_json:
            _emit_json(observation)
        else:
            status = observation["status"]
            console.print(
                f"{remote}/{branch}: {status}. Content was not verified.", markup=False
            )
            if status != "same":
                console.print(f"Run talos fetch {remote} {branch} to fetch this branch.", markup=False)
        return
    if deepen is not None or unshallow:
        import json

        if (deepen is not None and unshallow) or any([lazy, prune, all_remotes, tags]):
            raise typer.BadParameter("choose --deepen or --unshallow without other fetch modes")
        current = repo.current_branch() or "main"
        upstream = repo.branch_upstream(current) if remote is None and branch is None else None
        name = remote or (upstream["remote"] if upstream else "origin")
        ref = branch or (upstream["branch"] if upstream else current)
        ref = ref.removeprefix("refs/heads/")
        if "://" in name:
            raise typer.BadParameter("deepening needs a configured remote name")
        spec = repo.remote_list().get(name, {})
        if spec.get("url", "").startswith(("http://", "https://")):
            from talos_ci.remote.subset import deepen_http

            item = _run_remote(ref, lambda: deepen_http(repo, name, ref, deepen))
        else:
            item = _run_remote(
                ref,
                lambda: json.loads(repo._native.fetch_subset_json(name, ref, deepen, False, True)),
            )
        report = {"direction": "fetch", "reports": [item], "pruned": [], "tags": []}
    else:
        report = _run_remote(
            branch,
            lambda: fetch_remote(
                repo,
                remote,
                branch=branch,
                lazy=lazy,
                prune=prune,
                all_remotes=all_remotes,
                tags=tags,
            ),
        )
    if as_json:
        _emit_json(report)
        return
    for item in report["reports"]:
        console.print(
            f"Fetched [bold cyan]{item['remote']}/{item['branch']}[/bold cyan] ({item['snapshot_id'][:12]})"
        )
    for item in report["pruned"]:
        console.print(f"Pruned [yellow]{item}[/yellow]")
    for item in report["tags"]:
        console.print(f"Tag [bold]{item['branch']}[/bold] ({item['snapshot_id'][:12]})")
    if not (report["reports"] or report["pruned"] or report["tags"]):
        console.print("Already up to date.")
