"""Authenticated content-addressed transfer and compare-and-swap refs."""

import json
from typing import Annotated, Literal

from fastapi import APIRouter, HTTPException, Request, Response
from pydantic import BaseModel, Field, StringConstraints
from starlette.concurrency import run_in_threadpool

from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import (
    branch_name,
    branch_tip,
    enforce_locks,
    protect_branch,
    repo_lock,
    safe_path,
)

router = APIRouter(prefix="/v1/repos/{repo}", tags=["sync"])
Hash = Annotated[str, StringConstraints(pattern=r"^[0-9a-f]{64}$")]
BlobKind = Literal["chunks", "objects", "layouts"]
MAX_BLOB_BYTES = 64 * 1024 * 1024


class Missing(BaseModel):
    hashes: list[Hash] = Field(max_length=2048)


class RefUpdate(BaseModel):
    branch: str
    expected_old: Hash | None
    new: Hash


@router.get("")
def repo_metadata(repository: Repository) -> dict:
    branches = repository.branches()
    status = repository.status()
    branch_names = [b["name"] for b in branches]
    if "main" in branch_names:
        default_branch = "main"
    elif status.get("branch") and status["branch"] in branch_names:
        default_branch = status["branch"]
    elif branch_names:
        default_branch = branch_names[0]
    else:
        default_branch = status.get("branch") or "main"
    return {
        "default_branch": default_branch,
        "branches": [{"name": b["name"], "target": b["target"]} for b in branches],
    }


@router.post("/chunks/missing")
def missing(body: Missing, repository: Repository) -> dict:
    return {"missing": [hash_id for hash_id in body.hashes if not repository.has_raw_blob("chunk", hash_id)]}


@router.get("/refs")
def ref(repository: Repository, branch: str) -> dict:
    target = branch_tip(repository, branch_name(branch))
    if target is None:
        raise HTTPException(404, "Ref not found.")
    return {"target": target}


@router.put("/refs")
def update_ref(repo: str, body: RefUpdate, repository: Repository, request: Request, user: CurrentUser) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    with repo_lock(repository):
        if branch_tip(repository, branch) != body.expected_old:
            raise HTTPException(409, "Remote ref changed during push.")
        try:
            inventory = repository.collect_sync_inventory(body.new)
            if body.expected_old and body.expected_old not in inventory["snapshots"]:
                raise HTTPException(409, "Remote branch has history absent from the push.")
            for kind in ("object", "layout", "chunk"):
                if any(not repository.has_raw_blob(kind, value) for value in inventory[kind + "s"]):
                    raise HTTPException(422, f"Push is missing referenced {kind} data.")
            for snapshot in inventory["snapshots"]:
                for entry in repository.snapshot_tree(snapshot)["entries"]:
                    safe_path(repository.root, entry["path"])
            old = {
                entry["path"]: entry["artifact_id"]
                for entry in repository.snapshot_tree(body.expected_old)["entries"]
            } if body.expected_old else {}
            new = {entry["path"]: entry["artifact_id"] for entry in repository.snapshot_tree(body.new)["entries"]}
            enforce_locks(repository, {path for path in old.keys() | new.keys() if old.get(path) != new.get(path)},
                          user.username)
            for snapshot in inventory["snapshots"]:
                for derivation in repository.get_snapshot(snapshot)["snapshot"]["derivations"]:
                    repository.index_imported_derivation(derivation)
                repository.index_imported_snapshot(snapshot)
            if not repository.compare_and_swap_branch(branch, body.expected_old, body.new):
                raise HTTPException(409, "Remote ref changed during push.")
            repository.record_push(user.username, branch, body.expected_old, body.new)
        except (ValueError, RuntimeError) as exc:
            raise HTTPException(422, str(exc)) from exc
    from talos_ci.server.pulls import on_branch_updated

    on_branch_updated(
        request,
        repo,
        repository,
        branch=branch,
        snapshot_id=body.new,
        actor=user.username,
    )
    return {"target": body.new}


@router.api_route("/{kind}/{hash_id}", methods=["GET", "HEAD"])
def get_blob(kind: BlobKind, hash_id: Hash, repository: Repository, request: Request) -> Response:
    blob = kind[:-1]
    if not repository.has_raw_blob(blob, hash_id):
        raise HTTPException(404, "Blob not found.")
    if request.method == "HEAD":
        return Response()
    return Response(repository.export_raw_blob(blob, hash_id), media_type="application/octet-stream")


@router.put("/{kind}/{hash_id}", status_code=204)
async def put_blob(
    repo: str, kind: BlobKind, hash_id: Hash, repository: Repository, request: Request, user: CurrentUser,
) -> Response:
    require_repo_role(request, user, repo, "write")
    payload = bytearray()
    async for part in request.stream():
        if len(payload) + len(part) > MAX_BLOB_BYTES:
            raise HTTPException(413, "CAS blob is too large.")
        payload.extend(part)

    def store() -> None:
        blob = kind[:-1]
        data = bytes(payload)
        with repo_lock(repository):
            if repository.has_raw_blob(blob, hash_id):
                if repository.export_raw_blob(blob, hash_id) != data:
                    raise HTTPException(409, "An immutable blob already exists at this key.")
                return
            try:
                if blob == "layout" and json.loads(data).get("content_hash") != hash_id:
                    raise ValueError("Layout content hash does not match the key.")
                repository.import_raw_blob(blob, hash_id, data)
            except (RuntimeError, ValueError, AttributeError) as exc:
                raise HTTPException(422, "Invalid CAS blob.") from exc

    await run_in_threadpool(store)
    return Response(status_code=204)
