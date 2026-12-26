"""Durable hosted scratch-merge lifecycle shared across branch merges and pull requests."""

from __future__ import annotations

import json
import os
import shutil
from datetime import UTC, datetime
from hashlib import sha256
from pathlib import Path
from typing import Any

from fastapi import HTTPException, Request

from talos_ci._native import StorageDurabilityError
from talos_ci.server.accounts import ROLE_LEVELS
from talos_ci.server.auth import CurrentUser, role_for
from talos_ci.server.collab_settings import _collab
from talos_ci.server.project_registry import open_project
from talos_ci.server.webhooks import schedule_repo_webhooks
from talos_ci.server.workspaces import (
    _scratch_owner,
    author_offset,
    branch_name,
    branch_tip,
    enforce_locks,
    initialize_workspace,
    protect_branch,
    publish_snapshot,
    release_workspace,
    repo_lock,
    safe_path,
)
from talos_ci.vcs import TalosRepository, replace_durably


def merge_root(repo: TalosRepository, branch: str) -> Path:
    """Return the deterministic scratch directory for one target branch merge."""
    return repo.root / ".talos" / "workbench-merges" / sha256(branch.encode()).hexdigest()


def write_merge_state(location: Path, state: dict[str, Any]) -> None:
    """Replace merge operation state and sync its owned directories before returning."""
    replace_durably(
        location / "state.json",
        json.dumps(state, sort_keys=True).encode("utf-8"),
        location.parents[1],
    )


def read_merge_state(location: Path) -> dict[str, Any] | None:
    """Load persisted merge state if present."""
    state_file = location / "state.json"
    if not state_file.is_file():
        return None
    return json.loads(state_file.read_text(encoding="utf-8"))


def pending_merge_branches(repo: TalosRepository) -> list[str]:
    """Return the target branches that have a saved merge."""
    root = repo.root / ".talos" / "workbench-merges"
    if root.is_symlink() or not root.is_dir():
        return []
    states = (read_merge_state(item) for item in root.iterdir() if item.is_dir() and not item.is_symlink())
    return sorted(state["branch"] for state in states if state is not None)


def _conflict_payload(scratch: TalosRepository) -> list[dict[str, Any]]:
    items = []
    for conflict in scratch.status()["conflicts"]:
        entry = dict(conflict)
        if not conflict["kind"].startswith("binary"):
            target = safe_path(scratch.root, conflict["path"])
            if target.is_file():
                try:
                    entry["text"] = target.read_text(encoding="utf-8")
                except UnicodeDecodeError:
                    pass
        items.append(entry)
    return items


def _permissions_for(
    request: Request,
    repo: str,
    user: CurrentUser,
    state: dict[str, Any],
) -> dict[str, bool]:
    role = role_for(request, user, repo)
    can_write = role is not None and ROLE_LEVELS.get(role, 0) >= ROLE_LEVELS["write"]
    owns = state.get("actor") == user.username or role == "admin"
    return {
        "can_write": bool(can_write),
        "can_approve": bool(can_write and owns),
        "can_abort": bool(can_write and owns),
    }


def enrich_merge_payload(
    request: Request,
    repo: str,
    user: CurrentUser,
    scratch: TalosRepository,
    state: dict[str, Any],
) -> dict[str, Any]:
    """Build the versioned v2 pending-merge response while preserving legacy fields."""
    mesh_merge = scratch.pending_mesh_merge()
    generation = mesh_merge["generation"] if mesh_merge else state.get("generation", 1)
    op_id = mesh_merge["operation_id"] if mesh_merge else state.get("operation_id")
    return {
        **state,
        "schema_version": 2,
        "status": "prepared" if op_id and not mesh_merge else "conflict",
        "pending": True,
        "published_snapshot": state.get("published_snapshot"),
        "operation_id": op_id,
        "generation": generation,
        "conflicts": _conflict_payload(scratch),
        "mesh_merge": mesh_merge,
        "permissions": _permissions_for(request, repo, user, state),
    }


def published_merge_payload(
    request: Request, repo: str, user: CurrentUser, state: dict[str, Any],
) -> dict[str, Any]:
    return {
        **state,
        "schema_version": 2,
        "status": "published",
        "pending": True,
        "published_snapshot": state.get("published_snapshot") or state["prepared_snapshot"],
        "conflicts": [],
        "mesh_merge": None,
        "permissions": {**_permissions_for(request, repo, user, state), "can_abort": False},
    }


def merge_for_write(
    repository: TalosRepository, branch: str, actor: str, role: str
) -> tuple[Path, dict[str, Any]]:
    """Verify an active pending merge exists and the caller is authorized to mutate it."""
    location = merge_root(repository, branch)
    state = read_merge_state(location)
    if state is None:
        raise HTTPException(404, "No merge is pending on this branch.")
    if state["actor"] != actor and role != "admin":
        raise HTTPException(403, "This merge belongs to another user.")
    if state.get("operation_id") and not (state.get("prepared_snapshot") or state.get("published_snapshot")):
        pending = TalosRepository.open(location / "worktree").pending_mesh_merge()
        if pending:
            check_merge_version(state, pending["operation_id"])
            if state["generation"] != pending["generation"]:
                state["generation"] = pending["generation"]
                write_merge_state(location, state)
    return location, state


def validate_freshness(repository: TalosRepository, state: dict[str, Any]) -> None:
    """Verify target and named source branches have not moved since merge start."""
    branch = state["branch"]
    if branch_tip(repository, branch) != state["parent"]:
        raise HTTPException(409, "Target branch moved since the merge started. Cancel and retry.")
    source_branch = state.get("source_branch")
    if state.get("source_ref") and branch_tip(repository, source_branch) != state["source"]:
        raise HTTPException(
            409,
            f"Source branch '{source_branch}' moved since the merge started. Cancel and retry.",
        )

    policy = state.get("mesh_policy")
    if policy and TalosRepository.open(repository.root).mesh_policy_digest() != policy:
        raise HTTPException(409, "Mesh policy changed since review began. Cancel and retry.")


def check_merge_version(
    state: dict[str, Any], operation_id: str | None, generation: int | None = None,
) -> None:
    if operation_id is not None and operation_id != state.get("operation_id"):
        raise HTTPException(409, "Stale merge operation. Refresh the review.")
    if generation is not None and generation != state.get("generation"):
        raise HTTPException(409, "Stale merge generation. Refresh the review.")


def _complete_post_publish_bookkeeping(
    request: Request,
    repo: str,
    repository: TalosRepository,
    state: dict[str, Any],
    snapshot: str,
) -> dict[str, Any] | None:
    from talos_ci.server.pulls import _enrich_pr, on_branch_updated

    branch = state["branch"]
    actor = state["actor"]
    pr_out = None
    pr_number = state.get("pr_number")
    if pr_number is not None:
        store = _collab(repository)
        pr = store.get_pr(pr_number)
        if pr is not None and pr["state"] != "merged":
            updated = store.update_pr(
                pr_number,
                state="merged",
                head_snapshot=state["source"],
                base_snapshot=state["parent"],
                merged_at=datetime.now(UTC).isoformat(),
                merged_by=actor,
                merge_snapshot_id=snapshot,
            )
            schedule_repo_webhooks(
                repository.root,
                repo,
                "pr.merged",
                {
                    "summary": f"PR #{pr_number} merged into {branch} by {actor}: {pr['title']}",
                    "fields": {
                        "PR": f"#{pr_number}",
                        "Target": branch,
                        "Snapshot": snapshot[:12],
                        "Merged by": actor,
                    },
                },
                loop=request.app.state.jobs._loop,
            )
            pr_out = _enrich_pr(request, repository, store, updated or pr, include_threads=True)
        elif pr is not None:
            pr_out = _enrich_pr(request, repository, store, pr, include_threads=True)
    on_branch_updated(request, repo, repository, branch=branch, snapshot_id=snapshot, actor=actor)
    return pr_out


def reconcile_published_receipt(
    request: Request,
    repo: str,
    repository: TalosRepository,
    location: Path,
    state: dict[str, Any],
) -> dict[str, Any] | None:
    """Finish PR bookkeeping and cleanup if an earlier request published the ref before crashing."""
    published = state.get("published_snapshot")
    prepared = state.get("prepared_snapshot")
    if not published and prepared and branch_tip(repository, state["branch"]) == prepared:
        published = prepared
        state["published_snapshot"] = prepared
        write_merge_state(location, state)
    if not published:
        return None
    pr_out = _complete_post_publish_bookkeeping(request, repo, repository, state, published)
    shutil.rmtree(location, ignore_errors=True)
    release_workspace(repository, location / "worktree")
    out: dict[str, Any] = {
        "schema_version": 2,
        "status": "merged",
        "pending": False,
        "snapshot_id": published,
        "published_snapshot": published,
        "conflicts": [],
        "mesh_merge": None,
    }
    if pr_out is not None:
        out["pull"] = pr_out
    return out


def start_branch_merge(
    *,
    request: Request,
    repo: str,
    repository: TalosRepository,
    user: CurrentUser,
    role: str,
    branch: str,
    source_rev: str,
    strategy: str = "default",
    pr_number: int | None = None,
    admin_override: bool = False,
) -> dict[str, Any]:
    """Start a hosted branch or PR merge, persisting durable scratch state when review is needed."""
    target = branch_name(branch)
    protect_branch(target, role)
    offset = author_offset(request)
    location = merge_root(repository, target)
    with repo_lock(repository):
        if location.exists():
            existing = read_merge_state(location)
            if existing is not None and existing.get("published_snapshot"):
                reconcile_published_receipt(request, repo, repository, location, existing)
            else:
                raise HTTPException(409, "A merge is already pending on this branch.")
        parent = branch_tip(repository, target)
        if parent is None:
            raise HTTPException(404, "Target branch has no snapshots.")
        named_source = (
            source_rev.removeprefix("refs/heads/")
            if branch_tip(repository, source_rev.removeprefix("refs/heads/")) is not None
            else None
        )
        try:
            source = repository.get_snapshot(source_rev)["id"]
            for entry in repository.snapshot_tree(source)["entries"]:
                safe_path(repository.root, entry["path"])
        except StorageDurabilityError:
            raise
        except (RuntimeError, ValueError) as exc:
            raise HTTPException(422, str(exc)) from exc
        scratch_path = location / "worktree"
        scratch_path.mkdir(parents=True)
        keep = False
        try:
            scratch = initialize_workspace(repository, scratch_path, parent, branch=target)
            scratch.set_author_offset(offset)
            if named_source and named_source != target:
                scratch.set_branch_ref(named_source, source)
            merge_arg = named_source if (named_source and named_source != target) else source
            report = scratch.merge_v2(merge_arg, author=user.commit_author, strategy=strategy)
            if report["status"] == "squashed" and not report["pending"]:
                report["snapshot_id"] = scratch.commit(
                    f"Squash {source_rev} into {target}", author=user.commit_author
                )
                report["published_snapshot"] = report["snapshot_id"]
            if report["pending"] or report["status"] == "conflict":
                mesh_merge = report.get("mesh_merge")
                state = {
                    "branch": target,
                    "parent": parent,
                    "source": source,
                    "source_branch": named_source or source_rev,
                    "mesh_policy": scratch.mesh_policy_digest(),
                    "source_ref": f"refs/heads/{named_source}" if named_source else None,
                    "strategy": strategy,
                    "actor": user.username,
                    "pr_number": pr_number,
                    "admin_override": admin_override,
                    "operation_id": mesh_merge["operation_id"] if mesh_merge else None,
                    "generation": mesh_merge["generation"] if mesh_merge else 1,
                }
                write_merge_state(location, state)
                keep = True
                return enrich_merge_payload(request, repo, user, scratch, state)
            merged_snap = report.get("snapshot_id") or parent
            expected_src = (named_source, source) if named_source else None
            if merged_snap != parent:
                publish_snapshot(
                    repository,
                    scratch,
                    target,
                    parent,
                    merged_snap,
                    user.username,
                    expected_source=expected_src,
                )
            state_done = {
                "branch": target,
                "parent": parent,
                "source": source,
                "actor": user.username,
                "pr_number": pr_number,
            }
            pr_out = _complete_post_publish_bookkeeping(
                request, repo, repository, state_done, merged_snap
            )
            if pr_out is not None:
                report["pull"] = pr_out
            return report
        except HTTPException:
            raise
        except StorageDurabilityError:
            raise
        except (RuntimeError, OSError, ValueError) as exc:
            raise HTTPException(422, str(exc)) from exc
        finally:
            if not keep:
                shutil.rmtree(location, ignore_errors=True)
                release_workspace(repository, scratch_path)


def finalize_branch_merge(
    *,
    request: Request,
    repo: str,
    repository: TalosRepository,
    user: CurrentUser,
    role: str,
    branch: str,
    operation_id: str | None = None,
    expected_generation: int | None = None,
) -> dict[str, Any]:
    """Revalidate PR rules, freshness, approvals, and locks, then conditionally publish."""
    target = branch_name(branch)
    protect_branch(target, role)
    offset = author_offset(request)
    with repo_lock(repository):
        location, state = merge_for_write(repository, target, user.username, role)
        check_merge_version(state, operation_id, expected_generation)
        if receipt := reconcile_published_receipt(request, repo, repository, location, state):
            return receipt
        validate_freshness(repository, state)
        if state.get("pr_number") is not None:
            from talos_ci.server.pulls import _enrich_pr

            store = _collab(repository)
            pr = store.get_pr(state["pr_number"])
            if pr is None or pr["state"] != "open":
                raise HTTPException(409, "Associated pull request is no longer open.")
            enriched = _enrich_pr(request, repository, store, pr)
            can_override = bool(state.get("admin_override")) and (role == "admin" or user.admin)
            if not enriched["mergeable"] and not can_override:
                raise HTTPException(
                    409, "Pull request requirements no longer pass: " + "; ".join(enriched["blockers"])
                )
        scratch = TalosRepository.open(location / "worktree")
        scratch.set_author_offset(offset)
        status = scratch.status()
        pending_mesh = scratch.pending_mesh_merge()
        ordinary_conflicts = [c for c in status["conflicts"] if c["kind"] != "binary:mesh.openfoam"]
        if ordinary_conflicts:
            raise HTTPException(409, "Resolve all conflicts before completing the merge.")
        snapshot = state.get("prepared_snapshot")
        if snapshot:
            if scratch.resolve_rev("HEAD") != snapshot:
                raise HTTPException(409, "Prepared merge snapshot changed.")
        elif pending_mesh is not None:
            try:
                done = scratch.finish_merge_v2(abort=False)
            except StorageDurabilityError:
                raise
            except RuntimeError as exc:
                raise HTTPException(409, str(exc)) from exc
            if done.get("pending"):
                raise HTTPException(409, "Mesh merge still has unapproved or unresolved blockers.")
            snapshot = done.get("published_snapshot")
            if done["status"] == "squashed":
                snapshot = scratch.commit(
                    f"Squash {state['source'][:12]} into {target}", author=user.commit_author
                )
            if not snapshot:
                raise HTTPException(409, "Merge did not produce a publishable snapshot.")
        elif scratch.resolve_rev("HEAD") != state["parent"]:
            snapshot = scratch.resolve_rev("HEAD")
        else:
            enforce_locks(repository, {item["path"] for item in status["staged"]}, user.username)
            verb = "Squash" if state.get("strategy") == "squash" else "Merge"
            snapshot = scratch.commit(
                f"{verb} {state['source'][:12]} into {target}", author=user.commit_author
            )
        state["prepared_snapshot"] = snapshot
        write_merge_state(location, state)
        validate_freshness(repository, state)
        src_branch = state.get("source_branch")
        expected_src = (
            (src_branch, state["source"])
            if state.get("source_ref")
            else None
        )
        publish_snapshot(
            repository,
            scratch,
            target,
            state["parent"],
            snapshot,
            user.username,
            expected_source=expected_src,
        )
        state["published_snapshot"] = snapshot
        write_merge_state(location, state)
        pr_out = _complete_post_publish_bookkeeping(request, repo, repository, state, snapshot)
        shutil.rmtree(location, ignore_errors=True)
        release_workspace(repository, location / "worktree")
        out: dict[str, Any] = {
            "schema_version": 2,
            "status": "merged",
            "pending": False,
            "snapshot_id": snapshot,
            "published_snapshot": snapshot,
            "conflicts": [],
            "mesh_merge": None,
        }
        if pr_out is not None:
            out["pull"] = pr_out
        return out


def reconcile_pending_merges_on_startup(projects) -> None:
    """Re-verify GC pins for pending merges and clean up incomplete scratch stubs on startup."""
    for entry in projects.list():
        try:
            repo = open_project(entry)
        except (HTTPException, RuntimeError, OSError):
            continue
        merges_dir = repo.root / ".talos" / "workbench-merges"
        if merges_dir.is_symlink() or not merges_dir.is_dir():
            continue
        for item in merges_dir.iterdir():
            if item.is_symlink() or not item.is_dir():
                continue
            worktree = item / "worktree"
            state = read_merge_state(item)
            if state is not None:
                owner = _scratch_owner(worktree)
                repo.pin_gc(owner, "workspace", sha256(os.fsencode(owner)).hexdigest())
            elif not (worktree / ".talos" / "index.sqlite").is_file():
                shutil.rmtree(item, ignore_errors=True)
                release_workspace(repo, worktree)
