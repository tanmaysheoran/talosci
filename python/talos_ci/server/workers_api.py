"""Distributed remote worker registration, lease-based job queue, telemetry ingest, and completion API."""

from __future__ import annotations

import hmac
from typing import Any, Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.server.auth import authenticate
from talos_ci.server.webhooks import schedule_repo_webhooks
from talos_ci.workers.docker_runner import DEFAULT_DOCKER_IMAGES

from .worker_pool import ONLINE_WINDOW_SECONDS, WorkerPoolStore, _now_iso, _now_ts  # noqa: F401

router = APIRouter(prefix="/api/workers", tags=["workers"])

WORKER_SECRET_HEADER = "X-Talos-Worker-Secret"
def _require_worker_auth(request: Request) -> str:
    settings = request.app.state.projects.settings
    secret_expected = getattr(settings, "worker_secret", None)
    supplied = request.headers.get(WORKER_SECRET_HEADER)
    if secret_expected and supplied and hmac.compare_digest(supplied, secret_expected):
        return "worker-secret"
    user = getattr(request.state, "user", None) or authenticate(request)
    if user is None:
        raise HTTPException(401, "Worker authentication required.")
    return user.username




class RegisterWorkerRequest(BaseModel):
    worker_id: str | None = Field(default=None, max_length=64)
    name: str = Field(min_length=1, max_length=128)
    executor: Literal["docker", "slurm", "local"] = "docker"
    tags: list[str] = Field(default_factory=lambda: ["docker", "openfoam"])
    cpus: int = Field(default=4, ge=1, le=512)
    memory_gb: int = Field(default=8, ge=1, le=4096)
    docker_images: list[str] = Field(default_factory=lambda: list(DEFAULT_DOCKER_IMAGES))


class PollJobRequest(BaseModel):
    worker_id: str = Field(min_length=1, max_length=64)


class HeartbeatRequest(BaseModel):
    run_id: str | None = None
    lease_token: str | None = None


class WorkerEventsRequest(BaseModel):
    lease_token: str
    events: list[dict[str, Any]] = Field(default_factory=list, max_length=200)
    log_lines: list[str] = Field(default_factory=list, max_length=500)


class WorkerCompleteRequest(BaseModel):
    lease_token: str
    state: Literal["completed", "failed", "cancelled"]
    report: dict[str, Any] | None = None
    error: str | None = None
    atr_units: float | None = None
    passed: bool | None = None
    derivation_keys: list[str] = Field(default_factory=list)




@router.get("")
def list_workers(request: Request) -> dict[str, Any]:
    pool: WorkerPoolStore = request.app.state.worker_pool
    settings = request.app.state.projects.settings
    return {
        "workers": pool.list_workers(),
        "summary": pool.online_summary(settings.worker_execution_mode),
    }


@router.post("/register", status_code=201)
def register_worker(body: RegisterWorkerRequest, request: Request) -> dict[str, Any]:
    owner = _require_worker_auth(request)
    pool: WorkerPoolStore = request.app.state.worker_pool
    worker = pool.register_worker(
        worker_id=body.worker_id,
        name=body.name,
        owner=owner,
        executor=body.executor,
        tags=body.tags,
        cpus=body.cpus,
        memory_gb=body.memory_gb,
        docker_images=body.docker_images,
    )
    return {
        "worker": worker,
        "heartbeat_interval_s": 5,
        "lease_ttl_s": pool.lease_ttl_s,
    }


@router.post("/poll")
def poll_job(body: PollJobRequest, request: Request) -> dict[str, Any]:
    _require_worker_auth(request)
    pool: WorkerPoolStore = request.app.state.worker_pool
    job = pool.poll_job(body.worker_id)
    if job is None:
        return {"job": None}
    repository = request.app.state.projects.open(job["repo"])
    jobs_mgr = request.app.state.jobs
    store = jobs_mgr.store(repository.root)
    store.update_run(job["run_id"], state="running", started_at=_now_iso())
    store.append_event(
        job["run_id"],
        {
            "type": "log",
            "level": "info",
            "message": f"Dispatched to remote worker {body.worker_id}",
            "timestamp": _now_iso(),
            "meta": {"worker_id": body.worker_id},
        },
    )
    jobs_mgr.notify_run(job["run_id"])
    return {"job": job}


@router.post("/{worker_id}/heartbeat")
def worker_heartbeat(worker_id: str, body: HeartbeatRequest, request: Request) -> dict[str, Any]:
    _require_worker_auth(request)
    pool: WorkerPoolStore = request.app.state.worker_pool
    try:
        return pool.heartbeat(worker_id, run_id=body.run_id, lease_token=body.lease_token)
    except KeyError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.post("/jobs/{run_id}/events")
def ingest_worker_events(run_id: str, body: WorkerEventsRequest, request: Request) -> dict[str, Any]:
    _require_worker_auth(request)
    pool: WorkerPoolStore = request.app.state.worker_pool
    lease = pool.verify_lease(run_id, body.lease_token)
    if lease is None:
        raise HTTPException(403, "Invalid or expired job lease.")
    repository = request.app.state.projects.open(lease["repo"])
    jobs_mgr = request.app.state.jobs
    store = jobs_mgr.store(repository.root)
    for line in body.log_lines:
        store.append_log(run_id, line)
    for ev in body.events:
        store.append_event(run_id, ev)
    jobs_mgr.notify_run(run_id)
    return {"ok": True, "cancel_requested": bool(lease["cancel_requested"])}


@router.post("/jobs/{run_id}/complete")
def complete_worker_job(run_id: str, body: WorkerCompleteRequest, request: Request) -> dict[str, Any]:
    _require_worker_auth(request)
    pool: WorkerPoolStore = request.app.state.worker_pool
    lease = pool.verify_lease(run_id, body.lease_token)
    if lease is None:
        raise HTTPException(403, "Invalid or expired job lease.")
    repository = request.app.state.projects.open(lease["repo"])
    jobs_mgr = request.app.state.jobs
    store = jobs_mgr.store(repository.root)
    now = _now_iso()

    for d_key in body.derivation_keys:
        try:
            repository.index_imported_derivation(d_key)
        except RuntimeError:
            pass

    store.update_run(
        run_id,
        state=body.state,
        report=body.report,
        error=body.error,
        atr_units=body.atr_units,
        passed=body.passed,
        finished_at=now,
    )
    if body.state == "completed":
        store.append_event(
            run_id,
            {
                "type": "done",
                "level": "done",
                "message": "Remote worker completed pipeline run",
                "timestamp": now,
                "meta": {"report": body.report, "worker_id": lease["worker_id"]},
            },
        )
        schedule_repo_webhooks(
            repository.root,
            lease["repo"],
            "run.completed",
            {
                "summary": f"Remote run {run_id[:10]} ({lease['profile']}) completed",
                "fields": {"Run": run_id[:12], "Worker": str(lease["worker_id"])},
            },
            loop=jobs_mgr._loop,
        )
    else:
        store.append_event(
            run_id,
            {
                "type": "error",
                "level": "error",
                "message": body.error or f"Run {body.state}.",
                "timestamp": now,
                "meta": {"reason": body.state, "worker_id": lease["worker_id"]},
            },
        )
        if body.state == "failed":
            schedule_repo_webhooks(
                repository.root,
                lease["repo"],
                "run.failed",
                {
                    "summary": f"Remote run {run_id[:10]} failed: {body.error}",
                    "fields": {"Run": run_id[:12], "Worker": str(lease["worker_id"])},
                },
                loop=jobs_mgr._loop,
            )

    pool.finish_job(run_id, body.state, worker_id=lease["worker_id"])
    jobs_mgr.notify_run(run_id, terminal=True)
    return {"ok": True, "state": body.state}
