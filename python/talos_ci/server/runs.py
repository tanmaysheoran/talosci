"""Queued and persistent pipeline/study executions with cancellation, batched logs, and output serving."""

from __future__ import annotations

import asyncio
import logging
import threading
import time
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, Literal
from urllib.parse import urlsplit
from uuid import uuid4

from fastapi import APIRouter, HTTPException, Query, Request, Response, WebSocket
from fastapi.responses import PlainTextResponse
from pydantic import BaseModel, Field
from starlette.concurrency import run_in_threadpool

from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import PipelineConfig
from talos_ci.server.admin import usage
from talos_ci.server.auth import CurrentUser, User, authenticate, require_repo_role
from talos_ci.server.files import IMAGE_TYPES, file_kind
from talos_ci.server.projects import ProjectRegistry, Repository
from talos_ci.server.run_store import ACTIVE_STATES, TERMINAL_STATES, RunStore
from talos_ci.server.webhooks import schedule_repo_webhooks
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
from talos_ci.workers import RunCancelledError, WorkerRuntime, get_worker_spec

router = APIRouter(tags=["runs"])
logger = logging.getLogger(__name__)
RUNS = "/api/repos/{repo}/runs"


class RunRequest(BaseModel):
    profile: str = "fast"
    rev: str | None = None
    commit_message: str | None = None
    actor_type: Literal["human", "ci", "agent"] = "human"
    max_atr_units: float | None = Field(default=None, ge=0, allow_inf_nan=False)


def _now_iso() -> str:
    return datetime.now(UTC).isoformat()


def check_worker_policy(
    cfg: PipelineConfig,
    profile: str,
    *,
    hosted: bool,
    docker_policy: dict[str, Any] | None = None,
    workers_summary: dict[str, Any] | None = None,
) -> None:
    """Validate that every worker referenced by `cfg` under `profile` is permitted."""
    allow_docker = bool(docker_policy and docker_policy.get("enabled"))
    docker_available = bool(docker_policy and docker_policy.get("available"))
    remote_cfd_ready = bool(
        workers_summary
        and (
            int(workers_summary.get("docker_online", 0)) > 0
            or workers_summary.get("mode") == "remote"
        )
    )
    for stage_name, stage in cfg.stages.items():
        worker = str(cfg.resolve_profile_value(stage.worker, profile))
        spec = get_worker_spec(worker)
        if spec.hosted:
            continue
        params = cfg.resolve_profile_value(stage.params, profile)
        if isinstance(params, dict) and params.get("dry_run"):
            continue
        if remote_cfd_ready:
            continue
        if hosted and not allow_docker:
            raise HTTPException(
                403,
                f"Worker '{worker}' (stage '{stage_name}') requires Docker execution, "
                "which is disabled. Start the server with --allow-docker-workers, connect a remote `talos worker`, or use dry_run.",
            )
        if allow_docker and not docker_available:
            reason = (docker_policy or {}).get("reason") or "Docker daemon is unavailable."
            raise HTTPException(403, f"Worker '{worker}' cannot run: {reason}")


def enforce_run_quota(
    request: Request,
    repo: str,
    user: User,
    max_atr_units: float | None,
) -> float | None:
    """Enforce repo/user ATR quotas and single active run under quota."""
    accounts = request.app.state.accounts
    if accounts is None:
        return max_atr_units
    manager: JobManager = request.app.state.jobs
    with accounts.connect() as db:
        quotas = list(
            db.execute(
                "SELECT * FROM quotas WHERE (scope = 'repo' AND name = ?) OR (scope = 'user' AND name = ?)",
                (repo, user.username),
            )
        )
    if not quotas:
        return max_atr_units
    users_usage, repos_usage = usage(request)
    cap = max_atr_units
    for quota in quotas:
        per_repo = quota["scope"] == "repo"
        if any(
            job.state in ACTIVE_STATES
            and (job.repo == repo if per_repo else job.actor == user.username)
            for job in manager.active_jobs.values()
        ):
            raise HTTPException(409, "Another run is using this ATR quota.")
        consumed = repos_usage.get(repo, 0.0) if per_repo else users_usage.get(user.username, 0.0)
        remaining = quota["atr_units"] - consumed
        if remaining <= 0:
            raise HTTPException(409, "ATR quota exhausted.")
        cap = remaining if cap is None else min(cap, remaining)
    return cap


@dataclass
class ActiveJob:
    id: str
    repo: str
    root: Path
    profile: str
    actor: str
    store: RunStore
    state: str = "queued"
    cancel_event: threading.Event = field(default_factory=threading.Event)
    changed: asyncio.Event = field(default_factory=asyncio.Event)

    def publish(self, kind: str, meta: dict[str, Any], message: str | None = None) -> dict[str, Any]:
        if message is None and kind in {"cache_hit", "computed"}:
            message = (
                f'{meta["stage"]}: {kind.replace("_", " ")} '
                f'({meta["wall_seconds"] * 1000:.1f} ms, {meta["atr_units"]:.4f} AU)'
            )
        level = "error" if kind == "error" else "stage" if meta.get("stage") else kind
        msg = message or f'{meta.get("stage", "Pipeline")}: {kind.replace("_", " ")}'
        event = self.store.append_event(
            self.id,
            {
                "type": kind,
                "level": level,
                "message": msg,
                "timestamp": _now_iso(),
                "meta": meta,
            },
        )
        if kind not in {"output", "telemetry"}:
            self.store.append_log(self.id, f"[{level}] {msg}")
        self.changed.set()
        return event


class _TelemetryEmitter:
    """Throttles live solver telemetry (residuals & force coefficients) to <=2 Hz into RunStore."""

    def __init__(
        self,
        job: ActiveJob,
        loop: asyncio.AbstractEventLoop,
        *,
        min_interval_s: float = 0.4,
    ) -> None:
        self._job = job
        self._loop = loop
        self._min_interval_s = min_interval_s
        self._lock = threading.Lock()
        self._last_sent = 0.0
        self._pending: dict[str, Any] | None = None

    def emit(self, payload: dict[str, Any]) -> None:
        now = time.monotonic()
        to_send: dict[str, Any] | None = None
        with self._lock:
            if self._pending is not None:
                merged = {**self._pending, **payload}
                if "residuals" in self._pending and "residuals" in payload:
                    merged["residuals"] = {**self._pending["residuals"], **payload["residuals"]}
                self._pending = merged
            else:
                self._pending = dict(payload)
            if (now - self._last_sent) >= self._min_interval_s:
                to_send = self._pending
                self._pending = None
                self._last_sent = now
        if to_send is not None:
            self._write(to_send)

    def flush(self) -> None:
        to_send: dict[str, Any] | None = None
        with self._lock:
            if self._pending is not None:
                to_send = self._pending
                self._pending = None
                self._last_sent = time.monotonic()
        if to_send is not None:
            self._write(to_send)

    def _write(self, payload: dict[str, Any]) -> None:
        it = payload.get("iteration")
        msg = f"Telemetry iter={it}" if it is not None else "Telemetry update"
        self._job.store.append_event(
            self._job.id,
            {
                "type": "telemetry",
                "level": "telemetry",
                "message": msg,
                "timestamp": _now_iso(),
                "meta": payload,
            },
        )
        self._loop.call_soon_threadsafe(self._job.changed.set)


class _LogBatcher:
    """Batches worker stdout/stderr lines into RunStore log + periodic `output` events."""

    def __init__(
        self,
        job: ActiveJob,
        loop: asyncio.AbstractEventLoop,
        *,
        max_lines: int = 25,
        flush_interval_s: float = 0.1,
    ) -> None:
        self._job = job
        self._loop = loop
        self._max_lines = max_lines
        self._flush_interval_s = flush_interval_s
        self._buf: list[str] = []
        self._lock = threading.Lock()
        self._last_flush = time.monotonic()

    def write(self, line: str) -> None:
        clean = line.rstrip("\r\n")
        if not clean:
            return
        self._job.store.append_log(self._job.id, clean)
        chunk_to_send: str | None = None
        with self._lock:
            self._buf.append(clean)
            now = time.monotonic()
            if len(self._buf) >= self._max_lines or (now - self._last_flush) >= self._flush_interval_s:
                chunk_to_send = "\n".join(self._buf)
                self._buf.clear()
                self._last_flush = now
        if chunk_to_send:
            self._job.store.append_event(
                self._job.id,
                {
                    "type": "output",
                    "level": "output",
                    "message": chunk_to_send,
                    "timestamp": _now_iso(),
                    "meta": {},
                },
            )
            self._loop.call_soon_threadsafe(self._job.changed.set)

    def flush(self) -> None:
        chunk_to_send: str | None = None
        with self._lock:
            if self._buf:
                chunk_to_send = "\n".join(self._buf)
                self._buf.clear()
                self._last_flush = time.monotonic()
        if chunk_to_send:
            self._job.store.append_event(
                self._job.id,
                {
                    "type": "output",
                    "level": "output",
                    "message": chunk_to_send,
                    "timestamp": _now_iso(),
                    "meta": {},
                },
            )
            self._loop.call_soon_threadsafe(self._job.changed.set)


class JobManager:
    def __init__(
        self,
        *,
        concurrency: int = 2,
        docker_concurrency: int = 1,
        worker_pool: Any = None,
    ) -> None:
        self.active_jobs: dict[str, ActiveJob] = {}
        self.tasks: set[asyncio.Task] = set()
        self.pool = asyncio.Semaphore(concurrency)
        self.docker_pool = asyncio.Semaphore(max(1, docker_concurrency))
        self.worker_pool = worker_pool
        self._stores: dict[Path, RunStore] = {}
        self._stores_lock = threading.RLock()
        self._loop: asyncio.AbstractEventLoop | None = None
        self._remote_events: dict[str, asyncio.Event] = {}

    def bind_loop(self, loop: asyncio.AbstractEventLoop) -> None:
        self._loop = loop

    def notify_run(self, run_id: str, *, terminal: bool = False) -> None:
        ev = self._remote_events.get(run_id)
        if ev is not None:
            def _wake() -> None:
                ev.set()
                if terminal:
                    self._remote_events.pop(run_id, None)

            try:
                asyncio.get_running_loop()
                _wake()
            except RuntimeError:
                if self._loop is not None and not self._loop.is_closed():
                    self._loop.call_soon_threadsafe(_wake)
        active = self.active_jobs.get(run_id)
        if active is not None:
            if terminal:
                active.state = "completed"
                self.active_jobs.pop(run_id, None)
            if self._loop is not None and not self._loop.is_closed():
                self._loop.call_soon_threadsafe(active.changed.set)

    def store(self, root: Path) -> RunStore:
        resolved = Path(root).resolve()
        with self._stores_lock:
            existing = self._stores.get(resolved)
            if existing is None:
                existing = RunStore(resolved)
                self._stores[resolved] = existing
            return existing

    def recover(self, registry: ProjectRegistry) -> int:
        recovered = 0
        for proj in registry.list():
            try:
                recovered += self.store(proj.path).recover_interrupted()
            except Exception:
                logger.exception("Failed to recover runs for project %s", proj.id)
        return recovered

    def latest_for_repo(self, repo_id: str, root: Path) -> dict[str, Any] | None:
        try:
            return self.store(root).latest_run()
        except (RuntimeError, ValueError, OSError):
            return None

    def start(
        self,
        repo: str,
        root: Path,
        body: RunRequest,
        actor: str,
        parent: str | None,
        branch: str | None,
        working: bool,
        hosted: bool,
        *,
        kind: str = "pipeline",
        title: str | None = None,
        config: PipelineConfig | None = None,
        new_branch: bool = False,
        request_data: dict[str, Any] | None = None,
        work_dir: Path | None = None,
        docker_policy: dict[str, Any] | None = None,
        uses_docker: bool = False,
        route_remote: bool = False,
    ) -> dict[str, Any]:
        store = self.store(root)
        run_id = uuid4().hex
        run_title = title or f"{body.profile} pipeline"
        record = store.create_run(
            run_id=run_id,
            kind=kind,
            title=run_title,
            profile=body.profile,
            actor=actor,
            actor_type=body.actor_type,
            rev=parent,
            branch=branch,
            request_data=request_data or body.model_dump(),
            config_data=config.model_dump(by_alias=True) if config is not None else None,
        )
        if route_remote and self.worker_pool is not None:
            self._remote_events[run_id] = asyncio.Event()
            store.append_event(
                run_id,
                {
                    "type": "queued",
                    "level": "queued",
                    "message": f"Queued {run_title} ({body.profile}) for remote worker",
                    "timestamp": _now_iso(),
                    "meta": {"remote": True},
                },
            )
            self.worker_pool.enqueue_job(
                run_id=run_id,
                repo=repo,
                rev=parent,
                branch=branch,
                new_branch=new_branch,
                profile=body.profile,
                actor=actor,
                actor_type=body.actor_type,
                config=config.model_dump(by_alias=True) if config is not None else None,
                request_data=request_data or body.model_dump(),
                uses_docker=uses_docker,
            )
            return record

        job = ActiveJob(
            id=run_id,
            repo=repo,
            root=Path(root).resolve(),
            profile=body.profile,
            actor=actor,
            store=store,
        )
        self.active_jobs[run_id] = job
        job.publish("queued", {}, f"Queued {run_title} ({body.profile})")

        def _spawn() -> None:
            task = asyncio.create_task(
                self.execute(
                    job=job,
                    body=body,
                    parent=parent,
                    branch=branch,
                    working=working,
                    hosted=hosted,
                    config=config,
                    new_branch=new_branch,
                    work_dir=work_dir,
                    docker_policy=docker_policy,
                    uses_docker=uses_docker,
                )
            )
            self.tasks.add(task)
            task.add_done_callback(self.tasks.discard)

        try:
            asyncio.get_running_loop()
            _spawn()
        except RuntimeError:
            if self._loop is not None and not self._loop.is_closed():
                self._loop.call_soon_threadsafe(_spawn)
        return record

    async def execute(
        self,
        *,
        job: ActiveJob,
        body: RunRequest,
        parent: str | None,
        branch: str | None,
        working: bool,
        hosted: bool,
        config: PipelineConfig | None,
        new_branch: bool,
        work_dir: Path | None,
        docker_policy: dict[str, Any] | None,
        uses_docker: bool,
    ) -> None:
        loop = asyncio.get_running_loop()
        batcher = _LogBatcher(job, loop)
        telemetry = _TelemetryEmitter(job, loop)

        def work() -> dict[str, Any]:
            if job.cancel_event.is_set():
                raise RunCancelledError("Run was cancelled before starting.")
            source = TalosRepository.open(job.root)
            source.record_run(
                body.actor_type,
                job.actor,
                parent,
                {"id": job.id, "profile": body.profile},
            )
            with workspace(
                source,
                parent,
                branch=branch,
                working=working,
                work_dir=work_dir,
            ) as scratch:
                cfg = config if config is not None else workspace_pipeline_config(scratch.root)
                job.store.update_run(job.id, config=cfg.model_dump(by_alias=True))
                check_worker_policy(
                    cfg,
                    body.profile,
                    hosted=hosted,
                    docker_policy=docker_policy,
                )

                def event(kind: str, meta: dict[str, Any]) -> None:
                    if kind == "computed":
                        with repo_lock(source):
                            publish_derivation(source, scratch, meta["derivation_key"])
                    if kind != "done":
                        batcher.flush()
                        loop.call_soon_threadsafe(job.publish, kind, meta, meta.get("message"))

                config_cap = (
                    cfg.budgets.agent_max_atr_units
                    if body.actor_type == "agent"
                    else cfg.budgets.run_max_atr_units
                )
                cap = min(config_cap, body.max_atr_units) if body.max_atr_units is not None else config_cap
                runtime = WorkerRuntime(
                    run_id=job.id,
                    log=batcher.write,
                    emit_telemetry=telemetry.emit,
                    cancel=job.cancel_event,
                    work_dir=work_dir,
                    docker_policy=docker_policy,
                )
                report = run_pipeline(
                    scratch,
                    profile=body.profile,
                    config=cfg,
                    actor_type=body.actor_type,
                    actor_id=job.actor,
                    commit_message=body.commit_message,
                    max_atr_units=cap,
                    on_event=event,
                    cancel=job.cancel_event,
                    runtime=runtime,
                )
                batcher.flush()
                if branch and report.snapshot_id:
                    publish_snapshot(
                        source,
                        scratch,
                        branch,
                        parent,
                        report.snapshot_id,
                        job.actor,
                        new_branch=new_branch,
                    )
                return report.to_dict()

        try:
            async with self.pool:
                if job.cancel_event.is_set():
                    if job.state != "cancelled":
                        job.state = "cancelled"
                        job.store.update_run(
                            job.id,
                            state="cancelled",
                            error="Run cancelled.",
                            finished_at=_now_iso(),
                        )
                        job.publish("error", {"reason": "cancelled"}, "Run cancelled.")
                    return

                docker_sem = self.docker_pool if uses_docker else None
                if docker_sem is not None:
                    await docker_sem.acquire()
                try:
                    if job.cancel_event.is_set():
                        if job.state != "cancelled":
                            job.state = "cancelled"
                            job.store.update_run(
                                job.id,
                                state="cancelled",
                                error="Run cancelled.",
                                finished_at=_now_iso(),
                            )
                            job.publish("error", {"reason": "cancelled"}, "Run cancelled.")
                        return

                    job.state = "running"
                    job.store.update_run(job.id, state="running", started_at=_now_iso())
                    job.publish("log", {}, f"Starting run ({body.profile})")

                    report_dict: dict[str, Any] | None = None
                    error_msg: str | None = None
                    cancelled = False
                    try:
                        report_dict = await asyncio.to_thread(work)
                    except RunCancelledError as exc:
                        cancelled = True
                        error_msg = str(exc) or "Run cancelled."
                    except (RuntimeError, ValueError, FileNotFoundError) as exc:
                        error_msg = str(exc)
                    except HTTPException as exc:
                        error_msg = str(exc.detail)
                    except Exception:
                        logger.exception("Pipeline run %s failed", job.id)
                        error_msg = "Pipeline execution failed."
                    finally:
                        telemetry.flush()
                        batcher.flush()

                    if cancelled or job.cancel_event.is_set():
                        job.state = "cancelled"
                        job.store.update_run(
                            job.id,
                            state="cancelled",
                            error=error_msg or "Run cancelled.",
                            finished_at=_now_iso(),
                        )
                        job.publish("error", {"reason": "cancelled"}, error_msg or "Run cancelled.")
                    elif error_msg is not None:
                        job.state = "failed"
                        job.store.update_run(
                            job.id,
                            state="failed",
                            error=error_msg,
                            finished_at=_now_iso(),
                        )
                        job.publish("error", {"reason": "failed"}, error_msg)
                        schedule_repo_webhooks(
                            job.root,
                            job.repo,
                            "run.failed",
                            {
                                "summary": f"Run {job.id[:10]} ({body.profile}) failed: {error_msg}",
                                "fields": {
                                    "Run": job.id[:12],
                                    "Profile": body.profile,
                                    "Actor": job.actor,
                                },
                            },
                        )
                    else:
                        job.state = "completed"
                        job.store.update_run(
                            job.id,
                            state="completed",
                            report=report_dict,
                            atr_units=(report_dict or {}).get("total_atr_units"),
                            passed=(report_dict or {}).get("passed"),
                            finished_at=_now_iso(),
                        )
                        job.publish("done", {"report": report_dict}, "Pipeline run completed")
                        passed = bool((report_dict or {}).get("passed", True))
                        schedule_repo_webhooks(
                            job.root,
                            job.repo,
                            "run.completed",
                            {
                                "summary": f"Run {job.id[:10]} ({body.profile}) completed ({'gates passed' if passed else 'gates failed'})",
                                "fields": {
                                    "Run": job.id[:12],
                                    "Profile": body.profile,
                                    "Passed": str(passed),
                                    "ATR": f"{float((report_dict or {}).get('total_atr_units') or 0.0):.4f} AU",
                                },
                            },
                        )
                finally:
                    if docker_sem is not None:
                        docker_sem.release()
        finally:
            self.active_jobs.pop(job.id, None)

    def get_run(self, root: Path, run_id: str, *, include_details: bool = True) -> dict[str, Any]:
        record = self.store(root).get_run(run_id, include_details=include_details)
        if record is None:
            raise HTTPException(404, "Run not found.")
        return record

    def cancel(
        self,
        root: Path,
        run_id: str,
        *,
        actor: str,
        is_admin: bool,
    ) -> dict[str, Any]:
        store = self.store(root)
        record = store.get_run(run_id, include_details=True)
        if record is None:
            raise HTTPException(404, "Run not found.")
        if record["actor"] != actor and not is_admin:
            raise HTTPException(403, "Only the run initiator or a project admin can cancel this run.")
        if record["state"] in TERMINAL_STATES:
            raise HTTPException(409, f"Run is already {record['state']}.")

        active = self.active_jobs.get(run_id)
        if active is not None:
            active.cancel_event.set()
            if active.state == "queued":
                active.state = "cancelled"
                store.update_run(
                    run_id,
                    state="cancelled",
                    error="Run cancelled while queued.",
                    finished_at=_now_iso(),
                )
                active.publish("error", {"reason": "cancelled"}, "Run cancelled while queued.")
            else:
                active.publish("log", {"reason": "cancelling"}, "Cancellation requested…")
        else:
            if self.worker_pool is not None:
                self.worker_pool.request_cancel(run_id)
            store.update_run(
                run_id,
                state="cancelled",
                error="Run cancelled.",
                finished_at=_now_iso(),
            )
            store.append_event(
                run_id,
                {
                    "type": "error",
                    "level": "error",
                    "message": "Run cancelled.",
                    "timestamp": _now_iso(),
                    "meta": {"reason": "cancelled"},
                },
            )
            self.notify_run(run_id, terminal=True)
        return store.get_run(run_id, include_details=True)  # type: ignore[return-value]

    async def shutdown(self, grace_seconds: float = 5.0) -> None:
        if not self.tasks:
            return
        for job in list(self.active_jobs.values()):
            job.cancel_event.set()
        _done, pending = await asyncio.wait(list(self.tasks), timeout=grace_seconds)
        for task in pending:
            task.cancel()
        if pending:
            await asyncio.gather(*pending, return_exceptions=True)

    async def wait(self) -> None:
        if self.tasks:
            await asyncio.gather(*list(self.tasks))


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

    # Pre-flight worker policy check so forbidden Docker runs fail fast with 403.
    docker_policy = getattr(request.app.state, "docker_capability", None)
    pool = getattr(request.app.state, "worker_pool", None)
    workers_summary = pool.online_summary(settings.worker_execution_mode) if pool is not None else None
    uses_docker = False
    try:
        if working and (repository.root / "talos.yaml").is_file():
            cfg = workspace_pipeline_config(repository.root)
        elif parent is not None:
            import yaml as _yaml

            raw_cfg = repository.read_snapshot_file(parent, "talos.yaml")
            cfg = PipelineConfig.model_validate(_yaml.safe_load(raw_cfg.decode("utf-8")) or {})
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
        # Let the job surface detailed config errors in the run log if talos.yaml is missing/invalid.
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
    max_triangles: int = Query(default=40_000, ge=100, le=200_000),
) -> dict:
    store = request.app.state.jobs.store(repository.root)
    artifact_id, _ = _resolve_output_artifact(store, run_id, stage, name)
    try:
        art = await run_in_threadpool(repository.get_artifact, artifact_id)
        content_hash = art["content_hash"]
        return await run_in_threadpool(
            lambda: repository.mesh_preview(content_hash, max_triangles=max_triangles)
        )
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
                # Re-check once after seeing no active job to drain any final event.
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
