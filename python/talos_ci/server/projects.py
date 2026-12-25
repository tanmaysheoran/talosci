"""Project discovery and repo-scoped dependencies."""

from __future__ import annotations

import json
from collections.abc import Iterator
from contextlib import nullcontext
from dataclasses import asdict
from datetime import UTC, datetime
from ipaddress import IPv6Address, ip_address
from pathlib import Path
from time import perf_counter
from typing import Annotated, Literal

from fastapi import APIRouter, Depends, HTTPException, Query, Request
from pydantic import BaseModel, ConfigDict, Field

from talos_ci._native import StorageDurabilityError
from talos_ci.pipeline.schema import load_pipeline_config
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.project_files import delete_token, erase_project
from talos_ci.server.project_registry import (
    Project,
    ProjectRegistry,
    active_requests,
    open_project,
    registry_lock,
)
from talos_ci.server.settings import config_dir
from talos_ci.templates import Template
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api", tags=["projects"])


def registry(request: Request) -> ProjectRegistry:
    return request.app.state.projects


def open_repo(
    repo: str, request: Request, user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
) -> Iterator[TalosRepository]:
    require_repo_role(request, user, repo, "read")
    started = perf_counter()
    local = projects.settings.mode == "local"
    with registry_lock if local else nullcontext():
        repository = projects.open(repo)
        root = repository.root
        if local:
            active_requests[root] = active_requests.get(root, 0) + 1
    if hasattr(request.state, "authentication_seconds"):
        request.state.repository_seconds = perf_counter() - started
    try:
        yield repository
    finally:
        if local:
            with registry_lock:
                remaining = active_requests[root] - 1
                if remaining:
                    active_requests[root] = remaining
                else:
                    del active_requests[root]


Repository = Annotated[TalosRepository, Depends(open_repo)]


class OpenProject(BaseModel):
    path: str | None = Field(default=None, min_length=1)
    name: str | None = Field(default=None, min_length=1)
    template: Template | None = Field(default=None, max_length=64)
    description: str | None = Field(default=None, max_length=280)
    regulation_profile: str | None = Field(default=None, max_length=64)


def read_project_meta(root: Path) -> dict:
    meta_path = root / ".talos" / "workbench" / "project.json"
    if not meta_path.is_file():
        return {}
    try:
        data = json.loads(meta_path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def _summarize_project(item: Project, request: Request) -> dict:
    summary: dict = {
        "description": "",
        "regulation_profile": None,
        "branch_count": 0,
        "latest_snapshot": None,
        "updated_at": None,
        "last_run": None,
    }
    try:
        repo = open_project(item)
        meta = read_project_meta(item.path)
        summary["description"] = meta.get("description") or ""
        summary["regulation_profile"] = meta.get("regulation_profile")
        branches = repo.branches()
        summary["branch_count"] = len(branches)
        entries = repo.log(limit=1)
        if entries:
            head = entries[0]
            summary["latest_snapshot"] = {
                "id": head.get("id"),
                "message": head.get("message"),
                "author": head.get("author"),
                "actor_type": head.get("actor_type"),
                "timestamp": head.get("timestamp"),
                "gate_summary": head.get("gate_summary"),
            }
            summary["updated_at"] = head.get("timestamp")
            if not summary["regulation_profile"]:
                from talos_ci.pipeline.schema import load_snapshot_pipeline_config

                cfg = load_snapshot_pipeline_config(repo, head["id"])
                if cfg is not None:
                    summary["regulation_profile"] = cfg.project.regulation_profile
        elif (item.path / "talos.yaml").is_file() and not summary["regulation_profile"]:
            try:
                cfg = load_pipeline_config(item.path / "talos.yaml")
                summary["regulation_profile"] = cfg.project.regulation_profile
            except (RuntimeError, ValueError, OSError):
                summary["regulation_profile"] = summary.get("regulation_profile")
        if summary["updated_at"] is None and item.path.exists():
            summary["updated_at"] = datetime.fromtimestamp(item.path.stat().st_mtime, UTC).isoformat()
    except StorageDurabilityError:
        raise
    except HTTPException as exc:
        return {**summary, "error": exc.detail}
    except (RuntimeError, ValueError, OSError) as exc:
        return {**summary, "error": str(exc)}

    try:
        jobs = getattr(request.app.state, "jobs", None)
        if jobs is not None:
            if hasattr(jobs, "latest_for_repo"):
                summary["last_run"] = jobs.latest_for_repo(item.id, item.path)
            else:
                for job in reversed(list(jobs.jobs.values())):
                    if job.repo == item.id:
                        summary["last_run"] = job.payload()
                        break
    except (RuntimeError, ValueError, OSError):
        summary["last_run"] = None

    if request.app.state.projects.settings.mode == "local" and (token := delete_token(item.path)):
        summary["delete_token"] = token
    return summary


@router.get("/projects")
def list_projects(
    request: Request,
    user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
    summary: bool = Query(default=False),
) -> dict:
    accounts = request.app.state.accounts
    user_roles = None if (accounts is None or user.admin) else accounts.roles_for_user(user)
    with registry_lock if projects.settings.mode == "local" else nullcontext():
        records = []
        for item in projects.list():
            role = "admin" if user_roles is None else user_roles.get(item.id)
            if role:
                record: dict = {"id": item.id, "name": item.name, "role": role}
                if projects.settings.mode == "local":
                    record["path"] = str(item.path)
                if summary:
                    record.update(_summarize_project(item, request))
                records.append(record)
        default = records[0]["id"] if records else None
        return {
            "projects": records,
            "default": next((row["id"] for row in records if row["id"] == projects.default), default),
            "mode": projects.settings.mode,
        }


@router.post("/projects", status_code=201)
def register_project(
    body: OpenProject,
    request: Request,
    user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
) -> dict:
    if projects.settings.mode != "local":
        if body.path is not None:
            raise HTTPException(403, "Opening projects by path is only available in local mode.")
        if body.name is None:
            raise HTTPException(400, "A project name is required.")
        project = projects.create(
            body.name,
            body.template,
            author=user.username,
            description=body.description,
            regulation_profile=body.regulation_profile,
        )
        accounts = request.app.state.accounts
        if accounts is not None:
            with accounts.connect() as db:
                db.execute("DELETE FROM repo_members WHERE repo = ?", (project.id,))
                db.execute(
                    "INSERT INTO repo_members(repo, username, role) VALUES (?, ?, 'admin')",
                    (project.id, user.username),
                )
        return {"id": project.id, "name": project.name, "role": "admin"}
    if body.path is None:
        raise HTTPException(400, "A repository path is required.")
    try:
        return asdict(projects.register(body.path))
    except StorageDurabilityError:
        raise
    except (RuntimeError, OSError, ValueError) as exc:
        raise HTTPException(400, str(exc)) from exc


class RemoveProject(BaseModel):
    model_config = ConfigDict(extra="forbid")

    action: Literal["remove", "delete"]
    confirm_name: str | None = None
    delete_token: str | None = None


def _is_loopback(request: Request) -> bool:
    try:
        address = ip_address(request.client.host) if request.client is not None else None
    except ValueError:
        return False
    if isinstance(address, IPv6Address) and address.ipv4_mapped is not None:
        address = address.ipv4_mapped
    return address is not None and address.is_loopback


@router.delete("/projects/{project_id}")
def remove_project(
    project_id: str,
    body: RemoveProject,
    request: Request,
    user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
) -> dict:
    settings = projects.settings
    if settings.mode != "local":
        raise HTTPException(403, "Removing local projects is only available in local mode.")
    if not _is_loopback(request):
        raise HTTPException(403, "Removing local projects requires a loopback connection.")
    require_repo_role(request, user, project_id, "admin")
    with registry_lock:
        item = next((entry for entry in projects.list() if entry.id == project_id), None)
        if item is None:
            raise HTTPException(404, "Project not found.")
        if body.action == "delete":
            if item.name != body.confirm_name or not body.delete_token:
                raise HTTPException(422, "Confirm the exact project name and current folder identity.")
            if active_requests.get(item.path) or request.app.state.jobs.project_busy(item.id, item.path):
                raise HTTPException(423, "The project is busy. Try again when its operations finish.")
            registry_file = settings.projects_file.resolve()
            protected = [
                config_dir().resolve(), registry_file, registry_file.with_name("workers.sqlite"),
            ]
            if settings.effective_work_dir is not None:
                protected.append(settings.effective_work_dir)
            erase_project(item.path, body.delete_token, tuple(protected))
        try:
            projects.remove(item.id)
        except OSError as exc:
            raise HTTPException(500, "Could not update the local Workbench registry.") from exc
    return {"id": item.id, "action": body.action}
