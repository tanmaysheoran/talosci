"""Distributed remote worker registration, lease-based job queue, telemetry ingest, and completion API."""

from __future__ import annotations

import hmac
import json
import sqlite3
import time
from contextlib import contextmanager
from datetime import UTC, datetime
from pathlib import Path
from threading import RLock
from typing import Any, Literal
from uuid import uuid4

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.server.auth import authenticate
from talos_ci.server.webhooks import schedule_repo_webhooks

router = APIRouter(prefix="/api/workers", tags=["workers"])

WORKER_SECRET_HEADER = "X-Talos-Worker-Secret"
ONLINE_WINDOW_SECONDS = 45.0


def _now_iso() -> str:
    return datetime.now(UTC).isoformat()


def _now_ts() -> float:
    return time.time()


class WorkerPoolStore:
    """SQLite-backed remote worker registry and atomic job lease queue."""

    def __init__(self, db_path: Path, *, lease_ttl_s: int = 60) -> None:
        self.db_path = Path(db_path).resolve()
        self.lease_ttl_s = max(15, int(lease_ttl_s))
        self._lock = RLock()
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self._init_schema()

    @contextmanager
    def _connect(self):
        conn = sqlite3.connect(self.db_path, timeout=5.0)
        conn.row_factory = sqlite3.Row
        conn.execute("PRAGMA journal_mode = WAL")
        conn.execute("PRAGMA busy_timeout = 5000")
        conn.execute("PRAGMA foreign_keys = ON")
        try:
            with conn:
                yield conn
        finally:
            conn.close()

    def _init_schema(self) -> None:
        with self._lock, self._connect() as db:
            db.executescript(
                """
                CREATE TABLE IF NOT EXISTS workers (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    owner TEXT NOT NULL,
                    executor TEXT NOT NULL DEFAULT 'docker',
                    tags_json TEXT NOT NULL DEFAULT '[]',
                    cpus INTEGER NOT NULL DEFAULT 4,
                    memory_gb INTEGER NOT NULL DEFAULT 8,
                    docker_images_json TEXT NOT NULL DEFAULT '[]',
                    active_run_id TEXT,
                    last_seen_ts REAL NOT NULL,
                    last_seen_at TEXT NOT NULL,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS remote_jobs (
                    run_id TEXT PRIMARY KEY,
                    repo TEXT NOT NULL,
                    rev TEXT,
                    branch TEXT,
                    new_branch INTEGER NOT NULL DEFAULT 0,
                    profile TEXT NOT NULL,
                    actor TEXT NOT NULL,
                    actor_type TEXT NOT NULL DEFAULT 'human',
                    config_json TEXT,
                    request_json TEXT,
                    uses_docker INTEGER NOT NULL DEFAULT 0,
                    state TEXT NOT NULL DEFAULT 'queued',
                    worker_id TEXT,
                    lease_token TEXT,
                    lease_expires_ts REAL,
                    cancel_requested INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_remote_jobs_state ON remote_jobs(state, created_at ASC);
                """
            )

    def register_worker(
        self,
        *,
        worker_id: str | None = None,
        name: str,
        owner: str,
        executor: str = "docker",
        tags: list[str] | None = None,
        cpus: int = 4,
        memory_gb: int = 8,
        docker_images: list[str] | None = None,
    ) -> dict[str, Any]:
        wid = worker_id or f"wrk_{uuid4().hex[:12]}"
        now_ts = _now_ts()
        now_iso = _now_iso()
        with self._lock, self._connect() as db:
            db.execute(
                """
                INSERT INTO workers(
                    id, name, owner, executor, tags_json, cpus, memory_gb,
                    docker_images_json, active_run_id, last_seen_ts, last_seen_at, created_at
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, ?)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    owner = excluded.owner,
                    executor = excluded.executor,
                    tags_json = excluded.tags_json,
                    cpus = excluded.cpus,
                    memory_gb = excluded.memory_gb,
                    docker_images_json = excluded.docker_images_json,
                    last_seen_ts = excluded.last_seen_ts,
                    last_seen_at = excluded.last_seen_at
                """,
                (
                    wid,
                    name,
                    owner,
                    executor,
                    json.dumps(tags or []),
                    int(cpus),
                    int(memory_gb),
                    json.dumps(docker_images or []),
                    now_ts,
                    now_iso,
                    now_iso,
                ),
            )
            row = db.execute("SELECT * FROM workers WHERE id = ?", (wid,)).fetchone()
        return self._row_to_worker(row)  # type: ignore[arg-type]

    def _row_to_worker(self, row: sqlite3.Row) -> dict[str, Any]:
        online = (_now_ts() - float(row["last_seen_ts"])) <= ONLINE_WINDOW_SECONDS
        return {
            "id": row["id"],
            "name": row["name"],
            "owner": row["owner"],
            "executor": row["executor"],
            "tags": json.loads(row["tags_json"]) if row["tags_json"] else [],
            "cpus": int(row["cpus"]),
            "memory_gb": int(row["memory_gb"]),
            "docker_images": json.loads(row["docker_images_json"]) if row["docker_images_json"] else [],
            "active_run_id": row["active_run_id"],
            "last_seen_at": row["last_seen_at"],
            "created_at": row["created_at"],
            "online": online,
        }

    def list_workers(self) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute("SELECT * FROM workers ORDER BY last_seen_ts DESC").fetchall()
        return [self._row_to_worker(r) for r in rows]

    def online_summary(self, mode: str) -> dict[str, Any]:
        workers = [w for w in self.list_workers() if w["online"]]
        docker_online = sum(
            1
            for w in workers
            if w["executor"] in {"docker", "slurm"}
            or "docker" in w["tags"]
            or "openfoam" in w["tags"]
            or "slurm" in w["tags"]
        )
        return {
            "mode": mode,
            "online": len(workers),
            "docker_online": docker_online,
            "slurm_online": sum(1 for w in workers if w["executor"] == "slurm"),
        }

    def enqueue_job(
        self,
        *,
        run_id: str,
        repo: str,
        rev: str | None,
        branch: str | None,
        new_branch: bool,
        profile: str,
        actor: str,
        actor_type: str,
        config: dict[str, Any] | None,
        request_data: dict[str, Any] | None,
        uses_docker: bool,
    ) -> None:
        now = _now_iso()
        with self._lock, self._connect() as db:
            db.execute(
                """
                INSERT INTO remote_jobs(
                    run_id, repo, rev, branch, new_branch, profile, actor, actor_type,
                    config_json, request_json, uses_docker, state, created_at, updated_at
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'queued', ?, ?)
                """,
                (
                    run_id,
                    repo,
                    rev,
                    branch,
                    1 if new_branch else 0,
                    profile,
                    actor,
                    actor_type,
                    json.dumps(config) if config is not None else None,
                    json.dumps(request_data) if request_data is not None else None,
                    1 if uses_docker else 0,
                    now,
                    now,
                ),
            )

    def poll_job(self, worker_id: str) -> dict[str, Any] | None:
        now_ts = _now_ts()
        now_iso = _now_iso()
        with self._lock, self._connect() as db:
            w_row = db.execute("SELECT * FROM workers WHERE id = ?", (worker_id,)).fetchone()
            if w_row is None:
                return None
            db.execute(
                "UPDATE workers SET last_seen_ts = ?, last_seen_at = ? WHERE id = ?",
                (now_ts, now_iso, worker_id),
            )
            worker = self._row_to_worker(w_row)
            can_cfd = (
                worker["executor"] in {"docker", "slurm"}
                or "docker" in worker["tags"]
                or "openfoam" in worker["tags"]
                or "slurm" in worker["tags"]
            )
            rows = db.execute(
                "SELECT * FROM remote_jobs WHERE state = 'queued' ORDER BY created_at ASC"
            ).fetchall()
            chosen = None
            for row in rows:
                if bool(row["uses_docker"]) and not can_cfd:
                    continue
                chosen = row
                break
            if chosen is None:
                return None

            lease_token = f"lease_{uuid4().hex}"
            expires = now_ts + self.lease_ttl_s
            db.execute(
                """
                UPDATE remote_jobs
                SET state = 'running', worker_id = ?, lease_token = ?, lease_expires_ts = ?, updated_at = ?
                WHERE run_id = ? AND state = 'queued'
                """,
                (worker_id, lease_token, expires, now_iso, chosen["run_id"]),
            )
            db.execute(
                "UPDATE workers SET active_run_id = ? WHERE id = ?",
                (chosen["run_id"], worker_id),
            )
            return {
                "run_id": chosen["run_id"],
                "repo": chosen["repo"],
                "rev": chosen["rev"],
                "branch": chosen["branch"],
                "new_branch": bool(chosen["new_branch"]),
                "profile": chosen["profile"],
                "actor": chosen["actor"],
                "actor_type": chosen["actor_type"],
                "config": json.loads(chosen["config_json"]) if chosen["config_json"] else None,
                "request": json.loads(chosen["request_json"]) if chosen["request_json"] else None,
                "uses_docker": bool(chosen["uses_docker"]),
                "lease_token": lease_token,
                "lease_ttl_s": self.lease_ttl_s,
            }

    def heartbeat(self, worker_id: str, run_id: str | None = None, lease_token: str | None = None) -> dict[str, Any]:
        now_ts = _now_ts()
        now_iso = _now_iso()
        cancel_requested = False
        with self._lock, self._connect() as db:
            w = db.execute("SELECT id FROM workers WHERE id = ?", (worker_id,)).fetchone()
            if w is None:
                raise KeyError("Worker not registered.")
            db.execute(
                "UPDATE workers SET last_seen_ts = ?, last_seen_at = ? WHERE id = ?",
                (now_ts, now_iso, worker_id),
            )
            if run_id and lease_token:
                job = db.execute(
                    "SELECT cancel_requested FROM remote_jobs WHERE run_id = ? AND worker_id = ? AND lease_token = ?",
                    (run_id, worker_id, lease_token),
                ).fetchone()
                if job is not None:
                    cancel_requested = bool(job["cancel_requested"])
                    db.execute(
                        "UPDATE remote_jobs SET lease_expires_ts = ?, updated_at = ? WHERE run_id = ?",
                        (now_ts + self.lease_ttl_s, now_iso, run_id),
                    )
        return {"ok": True, "cancel_requested": cancel_requested}

    def verify_lease(self, run_id: str, lease_token: str) -> dict[str, Any] | None:
        with self._lock, self._connect() as db:
            row = db.execute(
                "SELECT * FROM remote_jobs WHERE run_id = ? AND lease_token = ?",
                (run_id, lease_token),
            ).fetchone()
        return dict(row) if row is not None else None

    def request_cancel(self, run_id: str) -> bool:
        now = _now_iso()
        with self._lock, self._connect() as db:
            cur = db.execute(
                "UPDATE remote_jobs SET cancel_requested = 1, updated_at = ? WHERE run_id = ? AND state IN ('queued', 'running')",
                (now, run_id),
            )
            return cur.rowcount > 0

    def finish_job(self, run_id: str, state: str, worker_id: str | None = None) -> None:
        now = _now_iso()
        with self._lock, self._connect() as db:
            db.execute(
                "UPDATE remote_jobs SET state = ?, updated_at = ? WHERE run_id = ?",
                (state, now, run_id),
            )
            if worker_id:
                db.execute(
                    "UPDATE workers SET active_run_id = NULL WHERE id = ? AND active_run_id = ?",
                    (worker_id, run_id),
                )

    def reap_expired_leases(self, jobs_manager: Any, projects: Any) -> int:
        now_ts = _now_ts()
        now_iso = _now_iso()
        expired: list[dict[str, Any]] = []
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT run_id, repo, worker_id FROM remote_jobs WHERE state = 'running' AND lease_expires_ts < ?",
                (now_ts,),
            ).fetchall()
            for r in rows:
                expired.append(dict(r))
                db.execute(
                    "UPDATE remote_jobs SET state = 'interrupted', updated_at = ? WHERE run_id = ?",
                    (now_iso, r["run_id"]),
                )
                if r["worker_id"]:
                    db.execute(
                        "UPDATE workers SET active_run_id = NULL WHERE id = ? AND active_run_id = ?",
                        (r["worker_id"], r["run_id"]),
                    )
        for item in expired:
            try:
                repo = projects.open(item["repo"])
                store = jobs_manager.store(repo.root)
                store.update_run(
                    item["run_id"],
                    state="interrupted",
                    error="Remote worker lease expired without heartbeat.",
                    finished_at=now_iso,
                )
                store.append_event(
                    item["run_id"],
                    {
                        "type": "error",
                        "level": "error",
                        "message": "Remote worker lease expired.",
                        "timestamp": now_iso,
                        "meta": {"reason": "lease_expired"},
                    },
                )
                jobs_manager.notify_run(item["run_id"], terminal=True)
            except (RuntimeError, OSError, KeyError):
                pass
        return len(expired)


# ---- Auth helper for workers ----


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


# ---- Pydantic schemas ----


class RegisterWorkerRequest(BaseModel):
    worker_id: str | None = Field(default=None, max_length=64)
    name: str = Field(min_length=1, max_length=128)
    executor: Literal["docker", "slurm", "local"] = "docker"
    tags: list[str] = Field(default_factory=lambda: ["docker", "openfoam"])
    cpus: int = Field(default=4, ge=1, le=512)
    memory_gb: int = Field(default=8, ge=1, le=4096)
    docker_images: list[str] = Field(default_factory=lambda: ["opencfd/openfoam-default:2406"])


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


# ---- Endpoints ----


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
