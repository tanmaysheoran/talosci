"""Branch and snapshot mutations against isolated staging areas."""

import json
import shutil
from hashlib import sha256
from pathlib import Path
from typing import Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.commits import CommitPlan, commit_changes
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import (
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
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/repos/{repo}", tags=["writes"])


class NewBranch(BaseModel):
    name: str
    start: str = "HEAD"


class Change(BaseModel):
    path: str
    text: str | None = Field(max_length=2_000_000)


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
    side: Literal["ours", "theirs","manual"]
    text: str | None = Field(None,max_length=2_000_000)


class Lock(BaseModel):
    path: str
    reason: str = Field(default="", max_length=1024)


def merge_root(repo: TalosRepository, branch: str) -> Path:
    return repo.root / ".talos" / "workbench-merges" / sha256(branch.encode()).hexdigest()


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
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
    return {"ok": True}


@router.post("/commits", status_code=201)
def commit(repo: str, body: Commit, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    changes = {item.path: item.text for item in body.changes}
    if not body.message.strip() or len(changes) != len(body.changes):
        raise HTTPException(400, "Provide a message and at most one change per path.")
    files_to_write = {
        path: text.encode("utf-8") for path, text in changes.items() if text is not None
    }
    paths_to_delete = {path for path, text in changes.items() if text is None}
    work_dir = request.app.state.projects.settings.effective_work_dir
    result = commit_changes(
        repository,
        CommitPlan(
            branch=branch,
            parent=body.parent,
            actor=user.username,
            author=user.commit_author,
            message=body.message,
            files_to_write=files_to_write,
            paths_to_delete=paths_to_delete,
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


def _conflict_payload(scratch: TalosRepository) -> list[dict]:
    items = []
    for conflict in scratch.status()["conflicts"]:
        entry = dict(conflict)
        if not conflict["kind"].startswith("binary"):
            target = path_at(scratch.root, conflict["path"])
            if target.is_file():
                try:
                    entry["text"] = target.read_text(encoding="utf-8")
                except UnicodeDecodeError:
                    pass
        items.append(entry)
    return items


@router.get("/merge")
def pending_merge(branch: str, repository: Repository) -> dict:
    location = merge_root(repository, branch_name(branch))
    with repo_lock(repository):
        if not (location / "state.json").is_file():
            return {"status": "none", "conflicts": []}
        state = json.loads((location / "state.json").read_text())
        scratch = TalosRepository.open(location / "worktree")
        return {**state, "status": "conflict", "conflicts": _conflict_payload(scratch)}


@router.post("/merge")
def merge(repo: str, body: Merge, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    location = merge_root(repository, branch)
    with repo_lock(repository):
        if location.exists():
            raise HTTPException(409, "A merge is already pending on this branch.")
        parent = branch_tip(repository, branch)
        if parent is None:
            raise HTTPException(404, "Target branch has no snapshots.")
        try:
            source = repository.get_snapshot(body.source)["id"]
            for entry in repository.snapshot_tree(source)["entries"]:
                safe_path(repository.root, entry["path"])
        except (RuntimeError, ValueError) as exc:
            raise HTTPException(422, str(exc)) from exc
        scratch_path = location / "worktree"
        scratch_path.mkdir(parents=True)
        keep = False
        try:
            scratch = initialize_workspace(repository, scratch_path, parent, branch=branch)
            report = scratch.merge(source, author=user.commit_author, strategy=body.strategy)
            if report["status"] == "squashed":
                report["snapshot_id"] = scratch.commit(f"Squash {body.source} into {branch}", author=user.commit_author)
            if report["status"] == "conflict":
                state = {
                    "branch": branch,
                    "parent": parent,
                    "source": source,
                    "source_branch": body.source,
                    "strategy": body.strategy,
                    "actor": user.username,
                }
                (location / "state.json").write_text(json.dumps(state))
                keep = True
                return {**report, **state, "conflicts": _conflict_payload(scratch)}
            if report["snapshot_id"] != parent:
                publish_snapshot(repository, scratch, branch, parent, report["snapshot_id"], user.username)
                _refresh_reviews(request, repo, repository, branch, report["snapshot_id"], user.username)
            return report
        except (RuntimeError, OSError, ValueError) as exc:
            raise HTTPException(422, str(exc)) from exc
        finally:
            if not keep:
                shutil.rmtree(location)
                release_workspace(repository, scratch_path)


def merge_for_write(repository: Repository, branch: str, actor: str, role: str) -> tuple[Path, dict]:
    location = merge_root(repository, branch)
    try:
        state = json.loads((location / "state.json").read_text())
    except FileNotFoundError as exc:
        raise HTTPException(404, "No merge is pending on this branch.") from exc
    if state["actor"] != actor and role != "admin":
        raise HTTPException(403, "This merge belongs to another user.")
    return location, state


@router.post("/resolve")
def resolve(repo: str, body: Resolve, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    with repo_lock(repository):
        location, state = merge_for_write(repository, branch, user.username, role)
        if branch_tip(repository, branch) != state["parent"]:
            raise HTTPException(409, "Branch moved since the merge started. Cancel the merge and try again.")
        scratch = TalosRepository.open(location / "worktree")
        target = path_at(scratch.root, body.path)
        if body.side == "manual":
            conflict = next((c for c in scratch.status()["conflicts"] if c["path"] == body.path), None)
            if not conflict or conflict["kind"].startswith("binary") or body.text is None:
                raise HTTPException(422, "Supply text for an unresolved text conflict.")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(body.text, encoding="utf-8")
        try:
            scratch.resolve(body.path, body.side)
            return {**state, "status": "conflict", "conflicts": _conflict_payload(scratch)}
        except RuntimeError as exc:
            raise HTTPException(422, str(exc)) from exc


@router.put("/merge")
def complete_merge(repo: str, branch: str, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(branch)
    protect_branch(branch, role)
    with repo_lock(repository):
        location, state = merge_for_write(repository, branch, user.username, role)
        if branch_tip(repository, branch) != state["parent"]:
            raise HTTPException(409, "Branch moved since the merge started.")
        scratch = TalosRepository.open(location / "worktree")
        status = scratch.status()
        if status["conflicts"]:
            raise HTTPException(409, "Resolve all conflicts before completing the merge.")
        enforce_locks(repository, {item["path"] for item in status["staged"]}, user.username)
        verb = "Squash" if state.get("strategy") == "squash" else "Merge"
        snapshot = scratch.commit(
            f"{verb} {state['source'][:12]} into {branch}", author=user.commit_author
        )
        publish_snapshot(repository, scratch, branch, state["parent"], snapshot, user.username)
        _refresh_reviews(request, repo, repository, branch, snapshot, user.username)
        shutil.rmtree(location)
        release_workspace(repository, location / "worktree")
        return {"status": "merged", "snapshot_id": snapshot, "conflicts": []}


@router.delete("/merge")
def cancel_merge(repo: str, branch: str, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    with repo_lock(repository):
        location, _ = merge_for_write(repository, branch_name(branch), user.username, role)
        shutil.rmtree(location)
        release_workspace(repository, location / "worktree")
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
        except RuntimeError as exc:
            raise HTTPException(404, str(exc)) from exc
    return {"ok": True}
