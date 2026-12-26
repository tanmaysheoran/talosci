"""Branch and snapshot mutations against isolated staging areas."""

import json
import shutil
from pathlib import Path
from typing import Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci._native import StorageDurabilityError
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.commits import CommitPlan, commit_changes
from talos_ci.server.mesh_merges import (
    check_merge_version,
    enrich_merge_payload,
    finalize_branch_merge,
    merge_for_write,
    merge_root,
    pending_merge_branches,
    published_merge_payload,
    read_merge_state,
    start_branch_merge,
    validate_freshness,
    write_merge_state,
)
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import (
    author_offset,
    branch_name,
    branch_tip,
    enforce_locks,
    protect_branch,
    release_workspace,
    repo_lock,
    safe_path,
)
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/repos/{repo}", tags=["writes"])


class NewBranch(BaseModel):
    name: str
    start: str = "HEAD"


class Change(BaseModel):
    path: str
    text: str | None = Field(max_length=2_000_000)
    source: str | None = None


class Commit(BaseModel):
    branch: str
    parent: str | None
    changes: list[Change] = Field(min_length=1, max_length=100)
    message: str = Field(min_length=1, max_length=4096)


class Merge(BaseModel):
    strategy: Literal["default","ff-only","no-ff","squash"] = "default"
    branch: str
    source: str


class Resolve(BaseModel):
    branch: str
    path: str
    side: Literal["ours", "theirs", "manual", "base"]
    text: str | None = Field(None, max_length=2_000_000)
    region: str | None = Field(default=None, max_length=128)
    whole_mesh: bool = False
    operation_id: str | None = None
    expected_generation: int | None = None
    request_id: str | None = Field(default=None, max_length=128)


class Lock(BaseModel):
    path: str
    reason: str = Field(default="", max_length=1024)


def path_at(root: Path, path: str) -> Path:
    try:
        return safe_path(root, path)
    except ValueError as exc:
        raise HTTPException(400, str(exc)) from exc


@router.post("/branches", status_code=201)
def create_branch(
    repo: str, body: NewBranch, repository: Repository, request: Request, user: CurrentUser,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.name)
    protect_branch(branch, role)
    with repo_lock(repository):
        try:
            target = repository.get_snapshot(body.start)["id"]
            if not repository.compare_and_swap_branch(
                branch, None, target, actor=user.username, operation="branch_create"
            ):
                raise HTTPException(409, "Branch already exists.")
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(400, str(exc)) from exc
    return {"name": branch, "target": target}


@router.delete("/branches")
def delete_branch(
    repo: str, name: str, repository: Repository, request: Request, user: CurrentUser,
    force: bool = False,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(name)
    protect_branch(branch, role)
    with repo_lock(repository):
        tip = branch_tip(repository, branch)
        merges_dir = repository.root / ".talos" / "workbench-merges"
        for state_file in merges_dir.glob("*/state.json"):
            pending = json.loads(state_file.read_text())
            if (
                pending.get("branch") == branch
                or pending.get("source_branch") == branch
                or (tip is not None and pending.get("source") == tip)
            ):
                raise HTTPException(
                    409, "Resolve or cancel the pending merge before deleting this branch."
                )
        try:
            repository.branch_delete(branch, force=force)
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
    return {"ok": True}


@router.post("/commits", status_code=201)
def commit(repo: str, body: Commit, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    changes = {item.path: item for item in body.changes}
    if not body.message.strip() or len(changes) != len(body.changes):
        raise HTTPException(400, "Provide a message and at most one change per path.")
    copies = {path: item.source for path, item in changes.items() if item.source is not None}
    if any(changes[path].text is not None for path in copies):
        raise HTTPException(400, "A change takes either new text or a source file, not both.")
    if copies and body.parent is None:
        raise HTTPException(400, "Renaming or copying needs a parent snapshot to read from.")
    files_to_write = {
        path: item.text.encode("utf-8") for path, item in changes.items() if item.text is not None
    }
    paths_to_delete = {
        path for path, item in changes.items() if item.text is None and item.source is None
    }
    work_dir = request.app.state.projects.settings.effective_work_dir
    result = commit_changes(
        repository,
        CommitPlan(
            branch=branch,
            parent=body.parent,
            actor=user.username,
            author=user.commit_author,
            author_offset_minutes=author_offset(request),
            message=body.message,
            files_to_write=files_to_write,
            paths_to_delete=paths_to_delete,
            copies=copies,
            allow_replace=True,
            require_all_staged=True,
            work_dir=work_dir,
        ),
    )
    _refresh_reviews(request,repo,repository,result.branch,result.snapshot_id,user.username)
    return {"snapshot_id": result.snapshot_id, "branch": result.branch}


def _refresh_reviews(request,repo,repository,branch,snapshot,actor):
    from talos_ci.server.pulls import on_branch_updated

    on_branch_updated(
        request,
        repo,
        repository,
        branch=branch,
        snapshot_id=snapshot,
        actor=actor,
    )


@router.get("/merge")
def pending_merge(
    repo: str, branch: str, repository: Repository, request: Request, user: CurrentUser
) -> dict:
    location = merge_root(repository, branch_name(branch))
    with repo_lock(repository):
        state = read_merge_state(location)
        if state is None:
            return {"schema_version": 2, "status": "none", "pending": False, "conflicts": [], "mesh_merge": None}
        if state.get("published_snapshot") or (
            state.get("prepared_snapshot") and branch_tip(repository, state["branch"]) == state["prepared_snapshot"]
        ):
            return published_merge_payload(request, repo, user, state)
        scratch = TalosRepository.open(location / "worktree")
        return enrich_merge_payload(request, repo, user, scratch, state)


@router.get("/merges")
def pending_merges(repository: Repository) -> dict:
    with repo_lock(repository):
        return {"branches": pending_merge_branches(repository)}


@router.post("/merge")
def merge(repo: str, body: Merge, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    return start_branch_merge(
        request=request,
        repo=repo,
        repository=repository,
        user=user,
        role=role,
        branch=body.branch,
        source_rev=body.source,
        strategy=body.strategy,
    )


@router.post("/resolve")
def resolve(repo: str, body: Resolve, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    if body.region is not None and body.whole_mesh:
        raise HTTPException(422, "Cannot combine region and whole_mesh resolution.")
    with repo_lock(repository):
        location, state = merge_for_write(repository, branch, user.username, role)
        check_merge_version(state, body.operation_id)
        validate_freshness(repository, state)
        scratch = TalosRepository.open(location / "worktree")
        if body.region is not None:
            if body.side == "manual":
                raise HTTPException(422, "Region resolution requires ours, theirs, or base.")
            try:
                updated = scratch.resolve_mesh_region(
                    body.path,
                    body.region,
                    body.side,
                    expected_generation=body.expected_generation,
                    actor=user.username,
                    request_id=body.request_id,
                )
            except StorageDurabilityError:
                raise
            except RuntimeError as exc:
                status = 409 if "stale" in str(exc).lower() else 422
                raise HTTPException(status, str(exc)) from exc
            state["generation"] = updated["generation"]
            write_merge_state(location, state)
            return enrich_merge_payload(request, repo, user, scratch, state)
        if body.whole_mesh:
            if body.side == "manual":
                raise HTTPException(422, "Whole-mesh resolution requires ours, theirs, or base.")
            try:
                updated = scratch.resolve_mesh_whole_group(
                    body.path,
                    body.side,
                    expected_generation=body.expected_generation,
                    actor=user.username,
                    request_id=body.request_id,
                )
            except StorageDurabilityError:
                raise
            except RuntimeError as exc:
                status = 409 if "stale" in str(exc).lower() else 422
                raise HTTPException(status, str(exc)) from exc
            state["generation"] = updated["generation"]
            write_merge_state(location, state)
            return enrich_merge_payload(request, repo, user, scratch, state)
        check_merge_version(state, body.operation_id, body.expected_generation)
        if body.side == "base":
            raise HTTPException(422, "Side 'base' requires region or whole_mesh.")
        target = path_at(scratch.root, body.path)
        if body.side == "manual":
            conflict = next((c for c in scratch.status()["conflicts"] if c["path"] == body.path), None)
            if not conflict or conflict["kind"].startswith("binary") or body.text is None:
                raise HTTPException(422, "Supply text for an unresolved text conflict.")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(body.text, encoding="utf-8")
        try:
            scratch.resolve(body.path, body.side)
            return enrich_merge_payload(request, repo, user, scratch, state)
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(422, str(exc)) from exc


@router.put("/merge")
def complete_merge(
    repo: str, branch: str, repository: Repository, request: Request, user: CurrentUser,
    operation_id: str | None = None, expected_generation: int | None = None,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    return finalize_branch_merge(
        request=request,
        repo=repo,
        repository=repository,
        user=user,
        role=role,
        branch=branch,
        operation_id=operation_id,
        expected_generation=expected_generation,
    )


@router.delete("/merge")
def cancel_merge(
    repo: str, branch: str, repository: Repository, request: Request, user: CurrentUser,
    operation_id: str | None = None, expected_generation: int | None = None,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    with repo_lock(repository):
        location, state = merge_for_write(repository, branch_name(branch), user.username, role)
        check_merge_version(state, operation_id, expected_generation)
        if state.get("published_snapshot") or (
            state.get("prepared_snapshot") and branch_tip(repository, state["branch"]) == state["prepared_snapshot"]
        ):
            raise HTTPException(409, "Merge already published. Finish bookkeeping instead.")
        worktree = location / "worktree"
        if (worktree / ".talos" / "index.sqlite").is_file():
            try:
                scratch = TalosRepository.open(worktree)
                if scratch.pending_mesh_merge() is not None:
                    scratch.finish_merge_v2(abort=True)
            except RuntimeError:
                pass
        shutil.rmtree(location, ignore_errors=True)
        release_workspace(repository, worktree)
    return {"ok": True}


@router.get("/locks")
def list_locks(repository: Repository) -> dict:
    return {"locks": repository.status()["locks"]}


@router.post("/locks")
def lock(repo: str, body: Lock, repository: Repository, request: Request, user: CurrentUser) -> dict:
    require_repo_role(request, user, repo, "write")
    path_at(repository.root, body.path)
    with repo_lock(repository):
        try:
            return repository.lock(body.path, owner=user.username, reason=body.reason)
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(423, str(exc)) from exc


@router.delete("/locks")
def unlock(repo: str, path: str, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    path_at(repository.root, path)
    with repo_lock(repository):
        if role != "admin":
            enforce_locks(repository, {path}, user.username)
        try:
            repository.unlock(path, force=True)
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(404, str(exc)) from exc
    return {"ok": True}
