"""Authenticated content-addressed transfer and compare-and-swap refs."""

import json
import logging
from contextlib import contextmanager
from typing import Annotated, Literal

from fastapi import APIRouter, HTTPException, Request, Response
from pydantic import BaseModel, Field, StringConstraints
from starlette.concurrency import run_in_threadpool

from talos_ci._native import PublicationAuditError, PublicationLockError, StorageDurabilityError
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
    force_with_lease: bool = False


class TagAnnotation(BaseModel):
    creator: str
    created_at: str
    message: str


class TagUpdate(BaseModel):
    name: str
    target: Hash
    annotation: TagAnnotation | None = None


def verified_inventory(repository: Repository, target: str) -> dict:
    """Check and confirm every dependency required to serve a pushed snapshot."""
    inventory = repository.collect_sync_inventory(target)
    if inventory["snapshot_id"] != target:
        raise HTTPException(422, "Push target is not a snapshot.")
    for kind in ("object", "layout", "chunk"):
        if any(not repository.has_raw_blob(kind, value) for value in inventory[kind + "s"]):
            raise HTTPException(422, f"Push is missing referenced {kind} data.")
    for snapshot in inventory["snapshots"]:
        for entry in repository.snapshot_tree(snapshot)["entries"]:
            safe_path(repository.root, entry["path"])
    for kind in ("chunk", "layout", "object"):
        repository._confirm_raw_blobs(kind, inventory[kind + "s"])
    return inventory


def _publication_inventory(request: Request, repository: Repository, target: str) -> dict:
    if request.app.state.projects.settings.publication_preflight:
        from talos_ci.server import publication

        return publication.verified_inventory(repository, target)
    return verified_inventory(repository, target)


def index_inventory(repository: Repository, inventory: dict) -> None:
    for snapshot in inventory["snapshots"]:
        for derivation in repository.get_snapshot(snapshot)["snapshot"]["derivations"]:
            repository.index_imported_derivation(derivation)
        repository.index_imported_snapshot(snapshot)


@router.get("")
def repo_metadata(repository: Repository, request: Request) -> dict:
    branches = repository.branches()
    current = repository.current_branch()
    branch_names = [b["name"] for b in branches]
    if "main" in branch_names:
        default_branch = "main"
    elif current in branch_names:
        default_branch = current
    elif branch_names:
        default_branch = branch_names[0]
    else:
        default_branch = current or "main"
    metadata = {
        "default_branch": default_branch,
        "capabilities": ["force-with-lease-v1", "tags-v1"],
        "tags": repository.tag_list(),
        "branches": [{"name": b["name"], "target": b["target"]} for b in branches],
    }
    settings = request.app.state.projects.settings
    if settings.transfer_capabilities:
        from talos_ci.remote.negotiation import PROTOCOL_LIMITS
        from talos_ci.server.transfer_api import capabilities

        if enabled := capabilities(settings):
            metadata["capabilities"].extend(enabled)
            metadata["batch_v1"] = PROTOCOL_LIMITS.advertisement()
    return metadata


@router.post("/chunks/missing")
def missing(body: Missing, repository: Repository) -> dict:
    return {
        "missing": [
            hash_id for hash_id in body.hashes if not repository.has_raw_blob("chunk", hash_id)
        ]
    }


@router.get("/refs")
def ref(repository: Repository, branch: str) -> dict:
    target = branch_tip(repository, branch_name(branch))
    if target is None:
        raise HTTPException(404, "Ref not found.")
    return {"target": target}


def _pending_receipt(kind: str) -> HTTPException:
    logging.getLogger(__name__).exception("Pending hosted %s audit receipt", kind)
    return HTTPException(
        500,
        f"The {kind} was published, but reference audit recovery is pending. "
        "Fetch and inspect the audit history before pushing again.",
    )


@contextmanager
def _after_publication(stage: str):
    try:
        yield
    except StorageDurabilityError:
        raise
    except Exception as exc:
        logging.getLogger(__name__).exception("Hosted push failed during %s", stage)
        raise HTTPException(
            500,
            f"The branch update succeeded, but {stage} failed. "
            "Fetch and inspect the audit history before pushing again.",
        ) from exc


@router.put("/refs")
def update_ref(
    repo: str, body: RefUpdate, repository: Repository, request: Request, user: CurrentUser
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    if body.force_with_lease:
        if branch in {"main", "master"}:
            raise HTTPException(403, "This branch is protected from history replacement.")
        if body.expected_old is None:
            raise HTTPException(422, "History replacement requires an expected snapshot.")
    with repo_lock(repository):
        if branch_tip(repository, branch) != body.expected_old:
            raise HTTPException(409, "Remote ref changed during push.")
        try:
            inventory = _publication_inventory(request, repository, body.new)
            if (
                body.expected_old
                and not body.force_with_lease
                and body.expected_old not in inventory["snapshots"]
            ):
                raise HTTPException(409, "Remote branch has history absent from the push.")
            old = (
                {
                    entry["path"]: (entry["artifact_id"], entry["mode"])
                    for entry in repository.snapshot_tree(body.expected_old)["entries"]
                }
                if body.expected_old
                else {}
            )
            new = {
                entry["path"]: (entry["artifact_id"], entry["mode"])
                for entry in repository.snapshot_tree(body.new)["entries"]
            }
            enforce_locks(
                repository,
                {path for path in old.keys() | new.keys() if old.get(path) != new.get(path)},
                user.username,
            )
            index_inventory(repository, inventory)
            updated = repository._native._publish_hosted_branch(
                branch, body.expected_old, body.new, user.username, body.force_with_lease
            )
            if not updated:
                raise HTTPException(409, "Remote ref changed during push.")
        except PublicationLockError as exc:
            raise HTTPException(423, str(exc)) from exc
        except PublicationAuditError as exc:
            raise _pending_receipt("branch") from exc
        except StorageDurabilityError:
            raise
        except (ValueError, RuntimeError) as exc:
            raise HTTPException(422, str(exc)) from exc
        with _after_publication("recording the push"):
            repository.record_push(user.username, branch, body.expected_old, body.new)
    with _after_publication("branch notification"):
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


@router.get("/tags")
def tag(repository: Repository, name: str) -> dict:
    from talos_ci.remote.protocol import checked_ref

    try:
        checked_ref(f"refs/tags/{name}")
    except ValueError as exc:
        raise HTTPException(400, "Invalid tag name.") from exc
    for item in repository.tag_list():
        if item["name"] == name:
            return item
    raise HTTPException(404, "Tag not found.")


@router.put("/tags")
def update_tag(
    repo: str, body: TagUpdate, repository: Repository, request: Request, user: CurrentUser
) -> dict:
    from talos_ci.remote.protocol import checked_ref

    require_repo_role(request, user, repo, "write")
    try:
        checked_ref(f"refs/tags/{body.name}")
        with repo_lock(repository):
            index_inventory(repository, _publication_inventory(request, repository, body.target))
            repository._native._publish_hosted_tag(body.model_dump_json())
    except PublicationAuditError as exc:
        raise _pending_receipt("tag") from exc
    except StorageDurabilityError:
        raise
    except (ValueError, RuntimeError) as exc:
        status = 409 if "already exists" in str(exc).lower() else 422
        raise HTTPException(status, str(exc)) from exc
    return body.model_dump()


@router.api_route("/{kind}/{hash_id}", methods=["GET", "HEAD"])
def get_blob(kind: BlobKind, hash_id: Hash, repository: Repository, request: Request) -> Response:
    blob = kind[:-1]
    if not repository.has_raw_blob(blob, hash_id):
        raise HTTPException(404, "Blob not found.")
    if request.method == "HEAD":
        return Response()
    return Response(
        repository.export_raw_blob(blob, hash_id), media_type="application/octet-stream"
    )


@router.put("/{kind}/{hash_id}", status_code=204)
async def put_blob(
    repo: str,
    kind: BlobKind,
    hash_id: Hash,
    repository: Repository,
    request: Request,
    user: CurrentUser,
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
                repository._confirm_raw_blobs(blob, [hash_id])
                return
            try:
                if blob == "layout" and json.loads(data).get("content_hash") != hash_id:
                    raise ValueError("Layout content hash does not match the key.")
                repository.import_raw_blob(blob, hash_id, data)
            except StorageDurabilityError:
                raise
            except (RuntimeError, ValueError, AttributeError) as exc:
                raise HTTPException(422, "Invalid CAS blob.") from exc

    await run_in_threadpool(store)
    return Response(status_code=204)
