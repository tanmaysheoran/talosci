"""Release and recovery operations on shared projects."""

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci._native import StorageDurabilityError
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.collab_store import CollabStore
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import branch_name, protect_branch, repo_lock

router = APIRouter(prefix="/api/repos/{repo}", tags=["references"])


class Rename(BaseModel):
    old: str
    new: str


class Tag(BaseModel):
    name: str
    revision: str = "HEAD"
    message: str | None = Field(None, max_length=4096)


@router.post("/branches/rename")
def rename(repo: str, body: Rename, repository: Repository, request: Request, user: CurrentUser):
    role = require_repo_role(request, user, repo, "write")
    old, new = branch_name(body.old), branch_name(body.new)
    protect_branch(old, role)
    protect_branch(new, role)
    with repo_lock(repository):
        store = CollabStore(repository.root)
        if store.has_open_review(old):
            raise HTTPException(
                409, "Close open pull requests referencing this branch before renaming."
            )
        if any((repository.root / ".talos/workbench-merges").glob("*/state.json")):
            raise HTTPException(409, "Finish the pending merge before renaming branches.")
        try:
            target = repository.branch_rename(old, new)
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
        return {"name": new, "target": target}


@router.get("/tags")
def tags(repository: Repository):
    return repository.tag_list()


@router.post("/tags", status_code=201)
def create_tag(repo: str, body: Tag, repository: Repository, request: Request, user: CurrentUser):
    require_repo_role(request, user, repo, "write")
    with repo_lock(repository):
        try:
            target = repository.tag_create(
                body.name, body.revision, body.message, actor=user.commit_author
            )
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
        return {"name": body.name, "target": target}


@router.delete("/tags")
def delete_tag(repo: str, name: str, repository: Repository, request: Request, user: CurrentUser):
    require_repo_role(request, user, repo, "admin")
    with repo_lock(repository):
        try:
            repository.tag_delete(name)
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
        return {"deleted": name}


@router.get("/reflog")
def reflog(repo: str, repository: Repository, request: Request, user: CurrentUser):
    require_repo_role(request, user, repo, "write")
    return repository.reflog(all=True)[:100]
