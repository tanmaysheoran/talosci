"""Shared sparse-workspace commit core for text edits and binary/folder uploads."""

from __future__ import annotations

import shutil
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from fastapi import HTTPException

from talos_ci.server.workspaces import (
    branch_tip,
    clear_scratch_locks,
    enforce_locks,
    publish_snapshot,
    repo_lock,
    safe_path,
    workspace,
)
from talos_ci.vcs import TalosRepository


class PathConflictError(Exception):
    def __init__(self, conflicts: list[str], message: str | None = None) -> None:
        self.conflicts = conflicts
        super().__init__(message or f"{len(conflicts)} path(s) already exist.")


@dataclass
class CommitPlan:
    branch: str
    parent: str | None
    actor: str
    message: str
    files_to_write: dict[str, Path | bytes] = field(default_factory=dict)
    paths_to_delete: set[str] = field(default_factory=set)
    allow_replace: bool = True
    require_all_staged: bool = False
    work_dir: Path | None = None
    new_branch: bool = False
    author: str | None = None


@dataclass
class CommitResult:
    snapshot_id: str
    branch: str
    added_reports: dict[str, dict[str, Any]]
    tree_entries: dict[str, str]


def _prefixes_of(path: str) -> set[str]:
    parts = path.split("/")
    out: set[str] = set()
    acc = ""
    for part in parts[:-1]:
        acc = f"{acc}/{part}" if acc else part
        out.add(acc)
    return out


def validate_path_clashes(
    existing_paths: set[str],
    incoming_paths: set[str],
    deleted_paths: set[str],
) -> None:
    """Reject file/directory name clashes within incoming paths and against existing tree."""
    surviving = (existing_paths - deleted_paths) | incoming_paths
    all_dir_prefixes: set[str] = set()
    for p in surviving:
        all_dir_prefixes.update(_prefixes_of(p))
    clashes = sorted(surviving & all_dir_prefixes)
    if clashes:
        raise HTTPException(
            409,
            f"Path clashes with an existing file or folder: {clashes[0]}",
        )


def commit_changes(source: TalosRepository, plan: CommitPlan) -> CommitResult:
    if not plan.message.strip():
        raise HTTPException(400, "A commit message is required.")
    all_paths = set(plan.files_to_write) | set(plan.paths_to_delete)
    if not all_paths:
        raise HTTPException(400, "Provide at least one file change.")
    if set(plan.files_to_write) & set(plan.paths_to_delete):
        raise HTTPException(400, "A path cannot be both written and deleted in the same commit.")

    for path in all_paths:
        try:
            safe_path(source.root, path)
        except ValueError as exc:
            raise HTTPException(400, str(exc)) from exc

    # Short critical section: check tip, existing tree, path clashes, conflicts, and locks.
    with repo_lock(source):
        current_tip = branch_tip(source, plan.branch)
        if not plan.new_branch and current_tip != plan.parent:
            raise HTTPException(
                409,
                "Branch moved since the selected snapshot. Refresh and try again.",
            )
        if plan.new_branch and current_tip is not None:
            raise HTTPException(409, "Branch already exists.")

        existing_entries = (
            {e["path"]: e["artifact_id"] for e in source.snapshot_tree(plan.parent)["entries"]}
            if plan.parent
            else {}
        )
        existing_paths = set(existing_entries)

        if not plan.allow_replace:
            conflicts = sorted(set(plan.files_to_write) & existing_paths)
            if conflicts:
                raise PathConflictError(conflicts)

        validate_path_clashes(existing_paths, set(plan.files_to_write), set(plan.paths_to_delete))
        enforce_locks(source, all_paths, plan.actor)

    # Heavy I/O and mesh/CDC ingest runs outside repo_lock in a sparse scratch workspace.
    try:
        with workspace(
            source,
            plan.parent,
            branch=plan.branch,
            materialize=all_paths,
            work_dir=plan.work_dir,
        ) as scratch:
            # Locks were already verified against `source`; remove scratch's copied lock rows
            # so lock owners are never blocked by the scratch workspace's local owner check.
            clear_scratch_locks(scratch)

            for path in plan.paths_to_delete:
                dest = safe_path(scratch.root, path)
                dest.unlink(missing_ok=True)

            for path, payload in plan.files_to_write.items():
                dest = safe_path(scratch.root, path)
                dest.parent.mkdir(parents=True, exist_ok=True)
                if isinstance(payload, Path):
                    shutil.copyfile(payload, dest)
                else:
                    dest.write_bytes(payload)

            reports_list = scratch.add(sorted(all_paths))
            added_reports = {item["path"]: item for item in reports_list}
            staged_paths = {item["path"] for item in scratch.status()["staged"]}
            if plan.require_all_staged and all_paths != staged_paths:
                raise HTTPException(422, "Some changes are ignored or match the existing snapshot.")
            if not staged_paths:
                raise HTTPException(422, "All changes are ignored or match the existing snapshot.")

            snapshot = scratch.commit(plan.message, author=plan.author or plan.actor)
            publish_snapshot(
                source,
                scratch,
                plan.branch,
                plan.parent,
                snapshot,
                plan.actor,
                new_branch=plan.new_branch,
            )
            tree_entries = {
                entry["path"]: entry["artifact_id"]
                for entry in scratch.snapshot_tree(snapshot)["entries"]
            }
            return CommitResult(
                snapshot_id=snapshot,
                branch=plan.branch,
                added_reports=added_reports,
                tree_entries=tree_entries,
            )
    except HTTPException:
        raise
    except (RuntimeError, OSError, ValueError) as exc:
        raise HTTPException(422, str(exc)) from exc
