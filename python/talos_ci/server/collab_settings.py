from __future__ import annotations

from typing import Any, Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.collab_store import CollabStore
from talos_ci.server.projects import Repository
from talos_ci.server.webhooks import (
    WEBHOOK_EVENTS,
    deliver_single_webhook,
    validate_webhook_url,
)
from talos_ci.vcs import TalosRepository

settings_router=APIRouter(tags=["pulls"])
class CollabPolicyUpdate(BaseModel):
    auto_ci_on_pr: bool | None = None
    auto_ci_on_push: bool | None = None
    auto_ci_profile: str | None = Field(default=None, min_length=1, max_length=64)
    require_passing_gates: bool | None = None
    required_approvals: int | None = Field(default=None, ge=0, le=20)


class CreateWebhookRequest(BaseModel):
    url: str = Field(min_length=8, max_length=1024)
    provider: Literal["generic", "discord", "slack"] = "generic"
    secret: str = Field(default="", max_length=256)
    events: list[str] | None = None
    enabled: bool = True


def _collab(repository: TalosRepository) -> CollabStore:
    return CollabStore(repository.root)


@settings_router.get("/settings/collab")
def get_collab_policy(repo: str, repository: Repository, request: Request, user: CurrentUser) -> dict[str, Any]:
    require_repo_role(request, user, repo, "read")
    return {"policy": _collab(repository).get_policy()}


@settings_router.put("/settings/collab")
def update_collab_policy(
    repo: str,
    body: CollabPolicyUpdate,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    return {"policy": _collab(repository).set_policy(**body.model_dump(exclude_none=True))}


@settings_router.get("/webhooks")
def list_webhooks(repo: str, repository: Repository, request: Request, user: CurrentUser) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    return {"webhooks": _collab(repository).list_webhooks()}


@settings_router.post("/webhooks", status_code=201)
def create_webhook(
    repo: str,
    body: CreateWebhookRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    try:
        clean_url = validate_webhook_url(body.url)
    except ValueError as exc:
        raise HTTPException(400, str(exc)) from exc
    events = [e for e in (body.events or sorted(WEBHOOK_EVENTS - {"ping"})) if e in WEBHOOK_EVENTS]
    if not events:
        raise HTTPException(400, "Select at least one valid webhook event.")
    hook = _collab(repository).create_webhook(
        url=clean_url,
        provider=body.provider,
        secret=body.secret,
        events=events,
        enabled=body.enabled,
    )
    return {"webhook": hook}


@settings_router.delete("/webhooks/{webhook_id}")
def delete_webhook(
    repo: str,
    webhook_id: str,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    if not _collab(repository).delete_webhook(webhook_id):
        raise HTTPException(404, "Webhook not found.")
    return {"ok": True}


@settings_router.post("/webhooks/{webhook_id}/test")
async def test_webhook(
    repo: str,
    webhook_id: str,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    store = _collab(repository)
    hook = store.get_webhook(webhook_id, include_secret=True)
    if hook is None:
        raise HTTPException(404, "Webhook not found.")
    delivery = await deliver_single_webhook(
        store,
        hook,
        repo,
        "ping",
        {
            "summary": f"Test notification from TalosCI repository '{repo}'",
            "fields": {"Triggered by": user.username},
        },
    )
    return {"delivery": delivery}


@settings_router.get("/webhooks/{webhook_id}/deliveries")
def list_webhook_deliveries(
    repo: str,
    webhook_id: str,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    store = _collab(repository)
    if store.get_webhook(webhook_id) is None:
        raise HTTPException(404, "Webhook not found.")
    return {"deliveries": store.list_deliveries(webhook_id)}
