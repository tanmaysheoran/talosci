"""Shared sparse-workspace commit core for text edits and binary/folder uploads."""

from __future__ import annotations

import shutil
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from fastapi import HTTPException

from talos_ci._native import StorageDurabilityError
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
    copies: dict[str, str] = field(default_factory=dict)
    allow_replace: bool = True
    require_all_staged: bool = False
    work_dir: Path | None = None
    new_branch: bool = False
    author: str | None = None
    author_offset_minutes: int = 0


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


def validate_copies(copies: dict[str, str], existing_paths: set[str], modes: dict[str, str]) -> None:
    for path, origin in copies.items():
        if origin not in existing_paths:
            raise HTTPException(400, f"Source file does not exist in the parent snapshot: {origin}")
        if modes[origin] == "120000":
            raise HTTPException(400, f"Symbolic links cannot be renamed or copied here: {origin}")
        if path in existing_paths:
            raise HTTPException(409, f"A file already exists at {path}. Choose another name.")


def commit_changes(source: TalosRepository, plan: CommitPlan) -> CommitResult:
    if not plan.message.strip():
        raise HTTPException(400, "A commit message is required.")
    written_paths = set(plan.files_to_write) | set(plan.copies)
    all_paths = written_paths | set(plan.paths_to_delete)
    if not all_paths:
        raise HTTPException(400, "Provide at least one file change.")
    if written_paths & set(plan.paths_to_delete):
        raise HTTPException(400, "A path cannot be both written and deleted in the same commit.")

    for path in all_paths | set(plan.copies.values()):
        try:
            safe_path(source.root, path)
        except ValueError as exc:
            raise HTTPException(400, str(exc)) from exc

    with repo_lock(source):
        current_tip = branch_tip(source, plan.branch)
        if not plan.new_branch and current_tip != plan.parent:
            raise HTTPException(
                409,
                "Branch moved since the selected snapshot. Refresh and try again.",
            )
        if plan.new_branch and current_tip is not None:
            raise HTTPException(409, "Branch already exists.")

        modes = (
            {e["path"]: e.get("mode", "0644") for e in source.snapshot_tree(plan.parent)["entries"]}
            if plan.parent
            else {}
        )
        existing_paths = set(modes)

        if not plan.allow_replace:
            conflicts = sorted(set(plan.files_to_write) & existing_paths)
            if conflicts:
                raise PathConflictError(conflicts)

        validate_copies(plan.copies, existing_paths, modes)
        validate_path_clashes(existing_paths, written_paths, set(plan.paths_to_delete))
        enforce_locks(source, all_paths, plan.actor)

    try:
        with workspace(
            source,
            plan.parent,
            branch=plan.branch,
            materialize=all_paths,
            work_dir=plan.work_dir,
        ) as scratch:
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

            for path, origin in plan.copies.items():
                dest = safe_path(scratch.root, path)
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(source.read_snapshot_file(plan.parent, origin))
                if modes[origin] == "0755":
                    dest.chmod(0o755)

            reports_list = scratch.add(sorted(all_paths))
            added_reports = {item["path"]: item for item in reports_list}
            staged_paths = {item["path"] for item in scratch.status()["staged"]}
            if plan.require_all_staged and all_paths != staged_paths:
                raise HTTPException(422, "Some changes are ignored or match the existing snapshot.")
            if not staged_paths:
                raise HTTPException(422, "All changes are ignored or match the existing snapshot.")

            scratch.set_author_offset(plan.author_offset_minutes)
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
    except StorageDurabilityError:
        raise
    except (RuntimeError, OSError, ValueError) as exc:
        raise HTTPException(422, str(exc)) from exc
