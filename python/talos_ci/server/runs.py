"""Queued and persistent pipeline/study executions with cancellation, batched logs, and output serving."""

from __future__ import annotations

import asyncio
import logging
import threading
from pathlib import Path
from typing import Any
from uuid import uuid4

from fastapi import HTTPException

from talos_ci._native import StorageDurabilityError
from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import PipelineConfig
from talos_ci.server.project_files import repository_present, run_database
from talos_ci.server.project_registry import ProjectRegistry, registry_lock
from talos_ci.server.run_store import TERMINAL_STATES, RunStore
from talos_ci.server.storage_errors import describe_storage_failure
from talos_ci.server.webhooks import schedule_repo_webhooks
from talos_ci.server.workspaces import (
    publish_derivation,
    publish_snapshot,
    repo_lock,
    workspace,
    workspace_pipeline_config,
)
from talos_ci.vcs import TalosRepository
from talos_ci.workers import RunCancelledError, WorkerRuntime

from .run_events import ActiveJob, _LogBatcher, _TelemetryEmitter
from .run_policy import RunRequest, _now_iso, check_worker_policy, enforce_run_quota  # noqa: F401
from .run_routes import router  # noqa: F401

logger = logging.getLogger(__name__)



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
        with registry_lock, self._stores_lock:
            db_path = run_database(root)
            if not repository_present(root) or db_path.parent.is_symlink() or db_path.is_symlink():
                raise FileNotFoundError("Project run storage is unavailable.")
            existing = self._stores.get(root)
            if existing is None or not existing.db_path.is_file():
                existing = RunStore(root)
                self._stores[root] = existing
            return existing

    def recover(self, registry: ProjectRegistry) -> int:
        recovered = 0
        for proj in registry.list():
            if not repository_present(proj.path) or not run_database(proj.path).is_file():
                continue
            try:
                recovered += self.store(proj.path).recover_interrupted()
            except Exception:
                logger.exception("Failed to recover runs for project %s", proj.id)
        return recovered

    def latest_for_repo(self, repo_id: str, root: Path) -> dict[str, Any] | None:
        if not repository_present(root) or not run_database(root).is_file():
            return None
        try:
            return self.store(root).latest_run()
        except (RuntimeError, ValueError, OSError):
            return None

    def project_busy(self, repo: str, root: Path) -> bool:
        return any(job.root == root for job in self.active_jobs.copy().values()) or (
            self.worker_pool is not None and self.worker_pool.has_active_jobs(repo)
        )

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
                    except StorageDurabilityError as exc:
                        error_msg = describe_storage_failure(f"pipeline run {job.id}", exc)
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
