from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .runs import JobManager

import asyncio
import logging
from pathlib import Path
from urllib.parse import urlsplit

from fastapi import APIRouter, HTTPException, Query, Request, Response, WebSocket
from fastapi.responses import PlainTextResponse
from starlette.concurrency import run_in_threadpool

from talos_ci._native import StorageDurabilityError
from talos_ci.server.auth import CurrentUser, authenticate, require_repo_role
from talos_ci.server.files import IMAGE_TYPES, file_kind
from talos_ci.server.mesh_previews import PreviewQuery, content_preview
from talos_ci.server.projects import Repository
from talos_ci.server.run_store import TERMINAL_STATES, RunStore
from talos_ci.server.workspaces import (
    branch_name,
    branch_tip,
    protect_branch,
    workspace_pipeline_config,
)
from talos_ci.workers import get_worker_spec

from .run_policy import RunRequest, check_worker_policy, enforce_run_quota

router=APIRouter(tags=["runs"])
RUNS="/api/repos/{repo}/runs"
logger=logging.getLogger(__name__)
def _resolve_output_artifact(
    store: RunStore,
    run_id: str,
    stage: str,
    name: str,
) -> tuple[str, str]:
    record = store.get_run(run_id, include_details=True)
    if record is None:
        raise HTTPException(404, "Run not found.")
    report = record.get("report") or {}
    stages_list = report.get("stages") or []
    artifact_id: str | None = None
    for item in stages_list:
        if item.get("stage") == stage:
            outputs = item.get("outputs") or {}
            if name in outputs:
                artifact_id = outputs[name]
            break
    if artifact_id is None:
        partial = (record.get("stages") or {}).get(stage) or {}
        outputs = partial.get("outputs") or {}
        artifact_id = outputs.get(name)
    if not artifact_id:
        raise HTTPException(404, f"Output '{stage}/{name}' not found for run {run_id}.")

    rel_path = name
    config = record.get("config") or {}
    stage_cfg = (config.get("stages") or {}).get(stage) or {}
    configured_path = (stage_cfg.get("outputs") or {}).get(name)
    if isinstance(configured_path, str) and configured_path:
        rel_path = configured_path
    return artifact_id, rel_path


@router.post(RUNS, status_code=202)
async def start_run(
    repo: str, repository: Repository, body: RunRequest, request: Request, user: CurrentUser,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    manager: JobManager = request.app.state.jobs
    settings = request.app.state.projects.settings
    selected = body.rev or "HEAD"
    hosted = settings.mode != "local"
    working = not hosted and body.rev is None
    active = repository.status()
    try:
        parent = repository.get_snapshot(selected)["id"]
    except RuntimeError as exc:
        if working and not active["head_snapshot"]:
            parent = None
        elif active["head_snapshot"] is None and selected in {"HEAD", active["branch"]}:
            raise HTTPException(409, "Create a snapshot before starting a run.") from exc
        else:
            raise HTTPException(404, "Run revision not found.") from exc
    branch = None
    if body.commit_message is not None:
        branch = active["branch"] if selected == "HEAD" else branch_name(selected)
        if not branch or branch_tip(repository, branch) != parent:
            raise HTTPException(409, "Select a branch to commit run outputs.")
        protect_branch(branch, role, body.actor_type)

    docker_policy = getattr(request.app.state, "docker_capability", None)
    pool = getattr(request.app.state, "worker_pool", None)
    workers_summary = pool.online_summary(settings.worker_execution_mode) if pool is not None else None
    uses_docker = False
    try:
        if working and (repository.root / "talos.yaml").is_file():
            cfg = workspace_pipeline_config(repository.root)
        elif parent is not None:
            from talos_ci.pipeline.schema import load_snapshot_pipeline_config

            cfg = load_snapshot_pipeline_config(repository, parent)
        else:
            cfg = None
        if cfg is not None:
            check_worker_policy(
                cfg,
                body.profile,
                hosted=hosted,
                docker_policy=docker_policy,
                workers_summary=workers_summary,
            )
            for st in cfg.stages.values():
                worker = str(cfg.resolve_profile_value(st.worker, body.profile))
                params = cfg.resolve_profile_value(st.params, body.profile)
                if not get_worker_spec(worker).hosted and not (isinstance(params, dict) and params.get("dry_run")):
                    uses_docker = True
    except HTTPException:
        raise
    except (RuntimeError, ValueError, OSError, FileNotFoundError):
        uses_docker = False

    cap = enforce_run_quota(request, repo, user, body.max_atr_units)
    if cap != body.max_atr_units:
        body = body.model_copy(update={"max_atr_units": cap})

    local_docker_ok = bool(docker_policy and docker_policy.get("enabled") and docker_policy.get("available"))
    route_remote = bool(
        pool is not None
        and (
            settings.worker_execution_mode == "remote"
            or (
                settings.worker_execution_mode == "hybrid"
                and uses_docker
                and not local_docker_ok
                and int((workers_summary or {}).get("docker_online", 0)) > 0
            )
        )
    )

    return manager.start(
        repo,
        repository.root,
        body,
        user.username,
        parent,
        branch,
        working,
        hosted,
        work_dir=settings.effective_work_dir,
        docker_policy=docker_policy,
        uses_docker=uses_docker,
        route_remote=route_remote,
    )


@router.get(RUNS)
async def list_runs(
    repo: str,
    repository: Repository,
    request: Request,
    limit: int = Query(default=50, ge=1, le=200),
    before: str | None = Query(default=None),
    state: str | None = Query(default=None),
    kind: str | None = Query(default=None),
) -> dict:
    store = request.app.state.jobs.store(repository.root)
    return {
        "runs": store.list_runs(limit=limit, before=before, state=state, kind=kind),
    }


@router.get(RUNS + "/{run_id}")
async def get_run(repo: str, repository: Repository, run_id: str, request: Request) -> dict:
    return request.app.state.jobs.get_run(repository.root, run_id, include_details=True)


@router.post(RUNS + "/{run_id}/cancel")
async def cancel_run(
    repo: str,
    repository: Repository,
    run_id: str,
    request: Request,
    user: CurrentUser,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    return request.app.state.jobs.cancel(
        repository.root,
        run_id,
        actor=user.username,
        is_admin=(role == "admin" or user.admin),
    )


@router.get(RUNS + "/{run_id}/log")
async def get_run_log(repo: str, repository: Repository, run_id: str, request: Request) -> PlainTextResponse:
    store = request.app.state.jobs.store(repository.root)
    if store.get_run(run_id) is None:
        raise HTTPException(404, "Run not found.")
    return PlainTextResponse(store.read_log(run_id))


@router.get(RUNS + "/{run_id}/outputs/{stage}/{name}")
async def get_run_output(
    repo: str,
    repository: Repository,
    run_id: str,
    stage: str,
    name: str,
    request: Request,
) -> Response:
    store = request.app.state.jobs.store(repository.root)
    artifact_id, rel_path = _resolve_output_artifact(store, run_id, stage, name)
    try:
        data = await run_in_threadpool(repository.read_artifact, artifact_id)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc
    ext = Path(rel_path).suffix.lower()
    return Response(
        data,
        media_type="application/octet-stream",
        headers={
            "X-Talos-Kind": file_kind(rel_path, data),
            "X-Talos-Artifact-Id": artifact_id,
            "X-Talos-Path": rel_path,
            "X-Talos-Media-Type": IMAGE_TYPES.get(ext, "application/octet-stream"),
            "X-Content-Type-Options": "nosniff",
        },
    )


@router.get(RUNS + "/{run_id}/outputs/{stage}/{name}/preview")
async def get_run_output_preview(
    repo: str,
    repository: Repository,
    run_id: str,
    stage: str,
    name: str,
    request: Request,
    options: PreviewQuery,
) -> Response:
    store = request.app.state.jobs.store(repository.root)
    artifact_id, _ = _resolve_output_artifact(store, run_id, stage, name)
    try:
        art = await run_in_threadpool(repository.get_artifact, artifact_id)
        return await run_in_threadpool(content_preview, repository, art["content_hash"], options)
    except StorageDurabilityError:
        raise
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.websocket("/ws/repos/{repo}/runs/{run_id}")
async def stream_run(
    websocket: WebSocket,
    repo: str,
    run_id: str,
    after: int | None = Query(default=None, ge=-1),
) -> None:
    origin = websocket.headers.get("origin")
    if origin and urlsplit(origin).netloc != websocket.headers.get("host"):
        await websocket.close(code=4403)
        return
    user = await run_in_threadpool(authenticate, websocket)
    if user is None:
        await websocket.close(code=4401)
        return
    try:
        await run_in_threadpool(require_repo_role, websocket, user, repo, "read")
        repository = await run_in_threadpool(websocket.app.state.projects.open, repo)
        manager: JobManager = websocket.app.state.jobs
        store = manager.store(repository.root)
        record = store.get_run(run_id)
        if record is None:
            raise HTTPException(404, "Run not found.")
    except HTTPException as exc:
        await websocket.close(code=4400 + exc.status_code - 400)
        return

    await websocket.accept()
    disconnect = asyncio.create_task(websocket.receive())
    cursor = -1 if after is None else after
    try:
        while not disconnect.done():
            events = store.get_events(run_id, after=cursor)
            for event in events:
                await websocket.send_json(event)
                cursor = max(cursor, int(event["seq"]))
            active = manager.active_jobs.get(run_id)
            remote_ev = manager._remote_events.get(run_id)
            if active is None and remote_ev is None:
                tail = store.get_events(run_id, after=cursor)
                for event in tail:
                    await websocket.send_json(event)
                    cursor = max(cursor, int(event["seq"]))
                await websocket.close()
                return
            current_rec = store.get_run(run_id)
            if (
                (active is not None and active.state in TERMINAL_STATES)
                or (current_rec is not None and current_rec["state"] in TERMINAL_STATES)
            ) and not store.get_events(run_id, after=cursor):
                await websocket.close()
                return
            wait_ev = active.changed if active is not None else remote_ev
            assert wait_ev is not None
            wait_ev.clear()
            if store.get_events(run_id, after=cursor):
                continue
            changed = asyncio.create_task(wait_ev.wait())
            try:
                await asyncio.wait({disconnect, changed}, return_when=asyncio.FIRST_COMPLETED)
            finally:
                changed.cancel()
    finally:
        disconnect.cancel()
