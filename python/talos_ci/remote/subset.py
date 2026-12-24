from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING, Any

from talos_ci.remote.hosted import clone_history, select_batch
from talos_ci.remote.protocol import checked_ref
from talos_ci.remote.sync import open_backend

if TYPE_CHECKING:
    from talos_ci.vcs import TalosRepository


def _check_depth(depth: int | None) -> None:
    if depth is not None and (type(depth) is not int or depth < 1):
        raise ValueError("History depth must be a positive whole number.")


def clone_subset_http(
    source_url: str,
    dest: str | Path,
    branch: str | None,
    depth: int | None,
    blobless: bool,
    *,
    client=None,
) -> dict[str, Any]:
    _check_depth(depth)
    spec = {"url": source_url}
    selection = {"mode": "subset", "depth": depth, "blobless": bool(blobless)}
    with open_backend(spec, client) as backend:
        batch = select_batch(backend, subset=True)
        _, report = clone_history(batch, spec, dest, branch, lazy=False, selection=selection)
    return {**report, "direction": "fetch"}


def deepen_http(
    repo: TalosRepository,
    remote: str,
    branch: str,
    depth: int | None,
    *,
    client=None,
) -> dict[str, Any]:
    _check_depth(depth)
    remotes = repo.remote_list()
    if "://" in remote or remote not in remotes:
        raise ValueError(f"Unknown remote '{remote}'. Deepening needs a configured remote name.")
    spec = remotes[remote]
    url = spec["url"]
    repo.check_remote_allowed(url)
    ref = checked_ref(f"refs/heads/{branch.removeprefix('refs/heads/')}")
    branch = ref.removeprefix("refs/heads/")
    tip = repo.get_ref(f"refs/remotes/{remote}/{branch}")
    if tip is None:
        raise RuntimeError(f"No tracking snapshot for '{remote}/{branch}' to deepen; fetch first.")
    selection = {"mode": "unshallow"} if depth is None else {"mode": "deepen", "depth": depth}
    acquisition = {
        "remote": remote,
        "branch": branch,
        "expected": tip,
        "target": tip,
        "selection": selection,
    }
    with open_backend(spec, client) as backend:
        batch = select_batch(backend, subset=True)
        from talos_ci.remote.receive import receive_branch

        return receive_branch(repo, batch, acquisition, expected_url=url)
