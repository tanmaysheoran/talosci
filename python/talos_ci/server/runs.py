"""Queued pipeline executions with ordered, scoped event history."""

import asyncio
import logging
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, Literal
from urllib.parse import urlsplit
from uuid import uuid4

from fastapi import APIRouter, HTTPException, Request, WebSocket
from pydantic import BaseModel, Field
from starlette.concurrency import run_in_threadpool

from talos_ci.pipeline.runner import run_pipeline
from talos_ci.server.admin import usage
from talos_ci.server.auth import CurrentUser, authenticate, require_repo_role
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import (
    branch_name,
    branch_tip,
    protect_branch,
    publish_derivation,
    publish_snapshot,
    repo_lock,
    workspace,
    workspace_pipeline_config,
)
from talos_ci.vcs import TalosRepository
from talos_ci.workers import get_worker_spec

router = APIRouter(tags=["runs"])
logger = logging.getLogger(__name__)
RUNS = "/api/repos/{repo}/runs"


class RunRequest(BaseModel):
    profile: str = "fast"
    rev: str | None = None
    commit_message: str | None = None
    actor_type: Literal["human", "ci", "agent"] = "human"
    max_atr_units: float | None = Field(default=None, ge=0, allow_inf_nan=False)


@dataclass
class Job:
    repo: str
    profile: str
    actor: str
    revision: str | None
    id: str = field(default_factory=lambda: uuid4().hex)
    state: str = "queued"
    report: dict | None = None
    error: str | None = None
    events: list[dict] = field(default_factory=list)
    changed: asyncio.Event = field(default_factory=asyncio.Event)

    def payload(self) -> dict:
        return {"id": self.id, "profile": self.profile, "state": self.state, "rev": self.revision,
                "actor": self.actor,
                "report": self.report, "error": self.error}

    def publish(self, kind: str, meta: dict, message: str | None = None) -> None:
        if message is None and kind in {"cache_hit", "computed"}:
            message = (
                f'{meta["stage"]}: {kind.replace("_", " ")} '
                f'({meta["wall_seconds"] * 1000:.1f} ms, {meta["atr_units"]:.4f} AU)'
            )
        self.events.append({
            "seq": len(self.events),
            "type": kind,
            "level": "error" if kind == "error" else "stage" if meta.get("stage") else kind,
            "message": message or f'{meta.get("stage", "Pipeline")}: {kind.replace("_", " ")}',
            "timestamp": datetime.now(UTC).isoformat(),
            "meta": meta,
        })
        self.changed.set()


class JobManager:
    def __init__(self) -> None:
        self.jobs: dict[str, Job] = {}
        self.tasks: set[asyncio.Task] = set()
        self.pool = asyncio.Semaphore(2)

    def start(
        self, repo: str, root: Path, body: RunRequest, actor: str,
        parent: str | None, branch: str | None, working: bool, hosted: bool,
    ) -> Job:
        finished = [key for key, job in self.jobs.items() if job.state in {"completed", "failed"}]
        for key in finished[:-100]:
            del self.jobs[key]
        job = Job(repo, body.profile, actor, parent)
        self.jobs[job.id] = job
        job.publish("queued", {}, f"Queued pipeline run ({body.profile})")
        task = asyncio.create_task(self.execute(job, root, body, branch, working, hosted))
        self.tasks.add(task)
        task.add_done_callback(self.tasks.discard)
        return job

    async def execute(
        self, job: Job, root: Path, body: RunRequest, branch: str | None,
        working: bool, hosted: bool,
    ) -> None:
        loop = asyncio.get_running_loop()

        def work() -> dict:
            source = TalosRepository.open(root)
            source.record_run(body.actor_type, job.actor, job.revision, {
                "id": job.id, "profile": body.profile,
            })
            with workspace(source, job.revision, branch=branch, working=working) as scratch:
                cfg = workspace_pipeline_config(scratch.root)
                for stage in cfg.stages.values():
                    worker = cfg.resolve_profile_value(stage.worker, body.profile)
                    if hosted and not get_worker_spec(worker).hosted:
                        params = cfg.resolve_profile_value(stage.params, body.profile)
                        if worker not in {"openfoam_simplefoam", "talos.workers.aero_openfoam"} or not params.get("dry_run"):
                            raise ValueError(f"Worker '{worker}' is unavailable in hosted mode.")

                def event(kind: str, meta: dict[str, Any]) -> None:
                    if kind == "computed":
                        with repo_lock(source):
                            publish_derivation(source, scratch, meta["derivation_key"])
                    if kind != "done":
                        loop.call_soon_threadsafe(job.publish, kind, meta, meta.get("message"))

                config_cap = cfg.budgets.agent_max_atr_units if body.actor_type == "agent" else cfg.budgets.run_max_atr_units
                cap = min(config_cap, body.max_atr_units) if body.max_atr_units is not None else config_cap
                report = run_pipeline(
                    scratch, profile=body.profile, actor_type=body.actor_type, actor_id=job.actor,
                    commit_message=body.commit_message, max_atr_units=cap, on_event=event,
                )
                if branch and report.snapshot_id:
                    publish_snapshot(source, scratch, branch, job.revision, report.snapshot_id, job.actor)
                return report.to_dict()

        async with self.pool:
            job.state = "running"
            job.publish("log", {}, f"Starting pipeline run ({body.profile})")
            try:
                job.report = await asyncio.to_thread(work)
            except (RuntimeError, ValueError, FileNotFoundError) as exc:
                job.error = str(exc)
            except HTTPException as exc:
                job.error = str(exc.detail)
            except Exception:
                logger.exception("Pipeline run %s failed", job.id)
                job.error = "Pipeline execution failed."
            if job.error is not None:
                job.state = "failed"
                job.publish("error", {}, job.error)
            else:
                job.state = "completed"
                job.publish("done", {"report": job.report}, "Pipeline run completed")

    def get(self, repo: str, run_id: str) -> Job:
        job = self.jobs.get(run_id)
        if job is None or job.repo != repo:
            raise HTTPException(404, "Run not found.")
        return job

    async def wait(self) -> None:
        await asyncio.gather(*self.tasks)


@router.post(RUNS, status_code=202)
async def start_run(
    repo: str, repository: Repository, body: RunRequest, request: Request, user: CurrentUser,
) -> dict:
    role = require_repo_role(request, user, repo, "write")
    manager: JobManager = request.app.state.jobs
    accounts = request.app.state.accounts
    selected = body.rev or "HEAD"
    hosted = request.app.state.projects.settings.mode != "local"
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

    if accounts is not None:
        with accounts.connect() as db:
            quotas = list(db.execute(
                "SELECT * FROM quotas WHERE (scope = 'repo' AND name = ?) OR (scope = 'user' AND name = ?)",
                (repo, user.username),
            ))
        if quotas:
            users, repos = usage(request)
            cap = body.max_atr_units
            for quota in quotas:
                per_repo = quota["scope"] == "repo"
                if any(
                    job.state in {"queued", "running"}
                    and (job.repo == repo if per_repo else job.actor == user.username)
                    for job in manager.jobs.values()
                ):
                    raise HTTPException(409, "Another run is using this ATR quota.")
                consumed = repos.get(repo, 0.0) if per_repo else users.get(user.username, 0.0)
                remaining = quota["atr_units"] - consumed
                if remaining <= 0:
                    raise HTTPException(409, "ATR quota exhausted.")
                cap = remaining if cap is None else min(cap, remaining)
            body = body.model_copy(update={"max_atr_units": cap})
    return manager.start(repo, repository.root, body, user.username, parent, branch, working, hosted).payload()


@router.get(RUNS)
async def list_runs(repo: str, repository: Repository, request: Request) -> dict:
    return {"runs": [
        job.payload() for job in reversed(request.app.state.jobs.jobs.values()) if job.repo == repo
    ]}


@router.get(RUNS + "/{run_id}")
async def get_run(repo: str, repository: Repository, run_id: str, request: Request) -> dict:
    return request.app.state.jobs.get(repo, run_id).payload()


@router.websocket("/ws/repos/{repo}/runs/{run_id}")
async def stream_run(websocket: WebSocket, repo: str, run_id: str) -> None:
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
        job = websocket.app.state.jobs.get(repo, run_id)
    except HTTPException as exc:
        await websocket.close(code=4400 + exc.status_code - 400)
        return
    await websocket.accept()
    disconnect = asyncio.create_task(websocket.receive())
    index = 0
    try:
        while not disconnect.done():
            for event in job.events[index:]:
                await websocket.send_json(event)
                index += 1
            if index < len(job.events):
                continue
            if job.state in {"completed", "failed"}:
                await websocket.close()
                return
            job.changed.clear()
            changed = asyncio.create_task(job.changed.wait())
            try:
                await asyncio.wait({disconnect, changed}, return_when=asyncio.FIRST_COMPLETED)
            finally:
                changed.cancel()
    finally:
        disconnect.cancel()
