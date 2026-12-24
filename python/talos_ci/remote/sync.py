"""Remote orchestration for push, fetch, pull, and clone."""

from __future__ import annotations

import json
from contextlib import contextmanager
from datetime import UTC, datetime
from importlib.metadata import entry_points
from pathlib import Path
from urllib.parse import urlparse

from talos_ci.remote.hosted import publish_once, select_batch, upload
from talos_ci.remote.http import HttpRemoteBackend
from talos_ci.remote.protocol import RefObservation, checked_hash, checked_ref
from talos_ci.remote.s3_backend import S3SigV4Backend
from talos_ci.remote.transfer import (
    download_revision,
    transfer_pin,
    transfer_report,
)
from talos_ci.vcs import TalosRepository


def native_file_backend():
    """Marker for the native local filesystem transfer implementation."""


def _spec(repo, remote):
    if remote.startswith(("http://", "https://", "s3://")):
        return {"url": remote}
    remotes = repo.remote_list()
    if remote not in remotes:
        raise ValueError(f"Unknown remote '{remote}'")
    return remotes[remote]


@contextmanager
def open_backend(spec, client):
    url = spec["url"]
    scheme = urlparse(url).scheme if "://" in url else "file"
    factories = entry_points(group="talos_ci.remote_backends", name=scheme)
    options = {"endpoint": spec.get("endpoint"), "region": spec.get("region"), "client": client}
    if factories:
        if len(factories) != 1:
            raise ValueError(f"Multiple remote backends registered for '{scheme}'.")
        factory = next(iter(factories)).load()
        backend = None if factory is native_file_backend else factory(url, **options)
    elif scheme == "s3":
        backend = S3SigV4Backend(url, **options)
    elif scheme in {"http", "https"}:
        backend = HttpRemoteBackend(url, client=client)
    elif scheme in {"file", "ssh"}:
        backend = None
    else:
        raise ValueError(f"No remote backend for '{scheme}'.")
    try:
        yield backend
    finally:
        if backend is not None:
            backend.close()


def _branch(repo, branch):
    branch = (branch or repo.current_branch() or "main").removeprefix("refs/heads/")
    return checked_ref(f"refs/heads/{branch}").removeprefix("refs/heads/")


def _upstream(repo, remote, branch):
    local = _branch(repo, branch)
    if remote is None and branch is None and (upstream := repo.branch_upstream(local)):
        return upstream["remote"], local, _branch(repo, upstream["branch"])
    return remote or "origin", local, local


def _tracking_name(remote):
    return "origin" if "://" in remote else remote


def _lease(repo, value, tracking, branch):
    if value in (None, False):
        return None
    if branch in {"main", "master"}:
        raise RuntimeError(f"Force-with-lease is disabled on protected branch '{branch}'.")
    if value is True:
        expected = repo.get_ref(f"refs/remotes/{tracking}/{branch}")
        if not expected:
            raise RuntimeError(f"No recorded remote tip for '{tracking}/{branch}'; fetch first.")
        return expected
    ref, sep, expected = value.partition(":")
    if not sep or ref.removeprefix("refs/heads/") != branch:
        raise ValueError(f"Specify --force-with-lease={branch}:<expected-snapshot>.")
    return checked_hash(expected)


def push_remote(
    repo: TalosRepository,
    remote_name: str | None = None,
    *,
    branch: str | None = None,
    s3_client=None,
    force_with_lease: str | bool | None = None,
    tags: bool = False,
) -> dict:
    """Publish a branch only after verifying ancestry, dependencies, and the observed remote tip."""
    if tags:
        from talos_ci.remote.tags import push_tags

        return push_tags(repo, remote_name or "origin", client=s3_client)

    remote_name, source, branch = _upstream(repo, remote_name, branch)
    spec = _spec(repo, remote_name)
    repo.check_remote_allowed(spec["url"])
    tracking = _tracking_name(remote_name)
    lease = _lease(repo, force_with_lease, tracking, branch)
    ref_name = f"refs/heads/{branch}"
    with open_backend(spec, s3_client) as backend:
        if backend is None:
            return repo.push_local_remote(
                remote_name, branch=source, destination=branch, expected_lease=lease
            )
        ensure = getattr(backend, "ensure_conditional_writes", None)
        publish = getattr(backend, "publish_ref", None)
        legacy_cas = getattr(backend, "compare_and_swap_ref", None)
        if publish is None and legacy_cas is None:
            raise RuntimeError("Remote does not support conditional ref updates.")
        batch = select_batch(backend, write=True)
        if lease is not None:
            ensure_lease = getattr(backend, "ensure_force_with_lease", None)
            if ensure_lease is not None:
                ensure_lease()
            elif not callable(getattr(backend, "preserve_displaced", None)):
                raise RuntimeError("Remote does not support force-with-lease.")

        tracking_before = repo.get_ref(f"refs/remotes/{tracking}/{branch}")
        observed = (
            backend.observe_ref(ref_name)
            if publish is not None
            else RefObservation(backend.get_ref(ref_name))
        )
        if lease is not None and observed.tip != lease:
            raise RuntimeError(f"Stale lease for '{tracking}/{branch}'.")
        tip = repo.get_ref(f"refs/heads/{source}")
        if tip is None:
            raise ValueError(f"Local branch not found: {source}")
        with transfer_pin(repo, tip):
            repo._native.validate_snapshot(tip, "push")
            inventory = repo.collect_sync_inventory(tip)
            if observed.tip and lease is None and observed.tip not in inventory["snapshots"]:
                raise RuntimeError(
                    "Remote branch has history absent from the push. Fetch and integrate it first."
                )
            if ensure is not None:
                ensure()
            report = transfer_report("push", remote_name, branch, tip)
            upload(repo, backend, batch, inventory, report)
            preserve = getattr(backend, "preserve_displaced", None)
            if lease is not None and lease != tip and preserve:
                preserve(
                    json.dumps(
                        {
                            "ref": ref_name,
                            "previous": lease,
                            "target": tip,
                            "actor": repo.effective_author(),
                            "reason": "force-with-lease",
                            "timestamp": datetime.now(UTC).isoformat(),
                        }
                    ).encode()
                )
            if batch is not None:
                publish_once(
                    lambda: publish(ref_name, observed, tip, force=lease is not None),
                    lambda: backend.get_ref(ref_name),
                    ref_name,
                    tip,
                )
            elif publish is not None:
                publish(ref_name, observed, tip, force=lease is not None)
            else:
                legacy_cas(ref_name, observed.tip, tip)
            recorded = repo.record_remote_ref(tracking, branch, tracking_before, tip)
            if not recorded and batch is not None:
                raise RuntimeError(
                    f"Remote published {tip}, but tracking ref '{tracking}/{branch}' changed. "
                    "Fetch to reconcile."
                )
    return report


def _fetch_branch(
    repo, backend, remote, branch, lazy, *, discovered=None, batch=None, expected_url=None
):
    if backend is None:
        return repo.fetch_local_remote(remote, branch=branch, lazy=lazy)
    tracking = _tracking_name(remote)
    if discovered is None:
        expected = repo.get_ref(f"refs/remotes/{tracking}/{branch}")
        tip = backend.get_ref(f"refs/heads/{branch}")
    else:
        expected, tip = discovered
    if tip is None:
        raise ValueError(f"Remote ref not found: {remote}/{branch}")
    if batch is not None:
        from talos_ci.remote.receive import receive_branch

        report = receive_branch(
            repo,
            batch,
            {
                "remote": tracking,
                "branch": branch,
                "expected": expected,
                "target": tip,
                "selection": {"mode": "full", "lazy": lazy},
            },
            expected_url=expected_url,
        )
        report["remote"] = remote
        return report
    report = transfer_report("fetch", remote, branch, tip)
    with transfer_pin(repo, tip):
        download_revision(repo, backend, tip, lazy, report)
        if not repo.record_remote_ref(tracking, branch, expected, tip):
            raise RuntimeError(f"Tracking ref '{tracking}/{branch}' changed during fetch.")
    return report


def _discover(repo, backend, remote):
    if backend is None:
        return repo.list_local_remote_refs(remote)
    if not hasattr(backend, "list_refs"):
        raise RuntimeError("Remote does not support ref discovery.")
    return backend.list_refs()


def fetch_remote(
    repo: TalosRepository,
    remote_name: str | None = None,
    *,
    branch: str | None = None,
    lazy: bool = False,
    prune: bool = False,
    all_remotes: bool = False,
    tags: bool = False,
    s3_client=None,
) -> dict:
    """Fetch tracked history without changing local branches, staging, or working files."""
    if branch is not None and all_remotes:
        raise ValueError("A branch cannot be coupled with --all.")
    if not all_remotes and remote_name is None:
        current = repo.current_branch()
        upstream = repo.branch_upstream(current) if current else None
        remote_name = upstream["remote"] if upstream else "origin"
    reports, pruned, fetched_tags = [], [], []
    for remote in repo.remote_list() if all_remotes else [remote_name]:
        spec = _spec(repo, remote)
        repo.check_remote_allowed(spec["url"])
        tracking = _tracking_name(remote)
        with open_backend(spec, s3_client) as backend:
            discover = branch is None or prune or tags
            hosted = type(backend) is HttpRemoteBackend
            selected = _branch(repo, branch) if branch is not None else None
            before = repo.remote_tracking_refs(tracking) if prune or (hosted and discover) else {}
            if hosted and not discover:
                before[selected] = repo.get_ref(f"refs/remotes/{tracking}/{selected}")
            batch = select_batch(backend)
            refs = _discover(repo, backend, remote) if discover or batch is not None else {}
            branches = [
                ref.removeprefix("refs/heads/") for ref in refs if ref.startswith("refs/heads/")
            ]
            for item in [selected] if selected is not None else branches:
                ref = checked_ref(f"refs/heads/{item}")
                observed = None
                if hosted:
                    tip = refs.get(ref)
                    if tip is None and batch is None:
                        tip = backend.get_ref(ref)
                    observed = before.get(item), tip
                reports.append(
                    _fetch_branch(
                        repo,
                        backend,
                        remote,
                        item,
                        lazy,
                        discovered=observed,
                        batch=batch,
                        expected_url=spec["url"] if remote == tracking else None,
                    )
                )
            if tags:
                from talos_ci.remote.tags import fetch_tags

                fetched_tags.extend(fetch_tags(repo, backend, remote, refs, lazy))
            if not prune:
                continue
            if batch is not None and remote == tracking and _spec(repo, remote) != spec:
                raise RuntimeError("Configured remote changed before prune.")
            for name, expected in before.items():
                if name not in branches and repo.delete_remote_ref(tracking, name, expected):
                    pruned.append(f"{tracking}/{name}")
    return {"direction": "fetch", "reports": reports, "pruned": pruned, "tags": fetched_tags}


def pull_remote(
    repo: TalosRepository,
    remote_name: str | None = None,
    *,
    branch: str | None = None,
    lazy: bool = False,
    force: bool = False,
    merge: bool = False,
    s3_client=None,
) -> dict:
    """Fetch a branch and integrate it using the guarded workspace transition."""
    remote_name, branch, source = _upstream(repo, remote_name, branch)
    result = fetch_remote(repo, remote_name, branch=source, lazy=lazy, s3_client=s3_client)
    report = result["reports"][0]
    report["direction"] = "pull"
    tip = report["snapshot_id"]
    local = repo.get_ref(f"refs/heads/{branch}")
    if local == tip:
        report["status"] = "up_to_date"
    elif local is None or repo.is_ancestor(local, tip):
        repo.integrate_fast_forward(branch, tip, lazy=lazy, force=force)
        report["status"] = "created" if local is None else "fast_forward"
    elif repo.is_ancestor(tip, local):
        report["status"] = "already_ahead"
    else:
        tracking_ref = f"{_tracking_name(remote_name)}/{source}"
        if not merge:
            raise RuntimeError(
                f"Local branch '{branch}' and '{tracking_ref}' have diverged. "
                f"Run `talos merge {tracking_ref}` (or `talos pull --merge`)."
            )
        if repo.current_branch() != branch:
            raise RuntimeError(f"Switch to '{branch}' before merging its remote history.")
        details = repo.merge_v2(f"refs/remotes/{_tracking_name(remote_name)}/{source}")
        report["status"] = f"merged:{details['status']}"
        report["merge_report"] = details
    return report


def default_clone_dest(source_url: str) -> Path:
    """Infer the default clone destination from the remote URL or path."""
    path = urlparse(source_url).path if "://" in source_url else source_url
    name = path.rstrip("/").rsplit("/", 1)[-1].removesuffix(".talos").removesuffix(".git")
    if not name or name in {".", ".."}:
        raise ValueError(
            f"Could not infer destination directory from '{source_url}'; pass DEST explicitly."
        )
    return Path(name)


def clone_remote(
    source_url: str,
    dest: str | Path | None = None,
    *,
    branch: str | None = None,
    lazy: bool = False,
    endpoint: str | None = None,
    region: str | None = None,
    s3_client=None,
) -> tuple[TalosRepository, dict]:
    """Clone a Talos remote into an empty directory."""
    target_dest = Path(dest) if dest is not None else default_clone_dest(source_url)
    if target_dest.is_symlink() or (
        target_dest.exists() and (not target_dest.is_dir() or any(target_dest.iterdir()))
    ):
        raise ValueError(f"Clone destination '{target_dest}' must be an empty directory.")

    parsed = urlparse(source_url)
    if "://" not in source_url or parsed.scheme == "file":
        return TalosRepository.clone_local_remote(
            source_url, target_dest, branch=branch or "main", lazy=lazy
        )

    spec = {"url": source_url, "endpoint": endpoint, "region": region}
    with open_backend(spec, s3_client) as backend:
        batch = select_batch(backend)
        if batch is not None:
            from talos_ci.remote.hosted import clone_history

            return clone_history(batch, spec, target_dest, branch, lazy=lazy)
        chosen = branch or (
            backend.repo_info().get("default_branch")
            if isinstance(backend, HttpRemoteBackend)
            else None
        )
        chosen = chosen or "main"
        checked_ref(f"refs/heads/{chosen}")
        repo = TalosRepository.init(target_dest, offline=False)
        (target_dest / ".talosignore").unlink(missing_ok=True)
        repo.remote_add("origin", source_url, endpoint=endpoint, region=region)
        report = _fetch_branch(repo, backend, "origin", chosen, lazy)
        if isinstance(backend, HttpRemoteBackend):
            for ref in backend.list_refs():
                if ref.startswith("refs/heads/") and ref != f"refs/heads/{chosen}":
                    _fetch_branch(repo, backend, "origin", ref.removeprefix("refs/heads/"), lazy)
        repo.integrate_fast_forward(chosen, report["snapshot_id"], lazy=lazy)
        if chosen != "main":
            repo.checkout(chosen, lazy=lazy)
    report["direction"] = "pull"
    return repo, report
