"""Remote TalosCI compute worker daemon (`talos worker start`) supporting Docker and Slurm executors."""

from __future__ import annotations

import shutil
import socket
import threading
from datetime import UTC, datetime
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

import httpx

from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import PipelineConfig
from talos_ci.remote.http import HttpRemoteBackend, credentials, server_origin
from talos_ci.vcs import TalosRepository
from talos_ci.workers import RunCancelledError, WorkerRuntime


def _now_iso() -> str:
    return datetime.now(UTC).isoformat()


class TalosWorkerAgent:
    """Polls a TalosCI control plane, syncs CAS snapshots, executes pipelines/CFD, and streams telemetry back."""

    def __init__(
        self,
        *,
        server_url: str,
        name: str | None = None,
        token: str | None = None,
        worker_secret: str | None = None,
        cache_dir: Path | None = None,
        executor: str = "docker",
        tags: list[str] | None = None,
        cpus: int = 4,
        memory_gb: int = 8,
        docker_images: list[str] | None = None,
        slurm_config: dict[str, Any] | None = None,
        poll_interval_s: float = 2.0,
        client: httpx.Client | None = None,
    ) -> None:
        self.origin = server_origin(server_url)
        self.name = name or f"{socket.gethostname()}-{executor}"
        self.token = token or credentials().get(self.origin)
        self.worker_secret = worker_secret
        self.cache_dir = Path(cache_dir or (Path.home() / ".cache" / "talos-worker")).resolve()
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.executor = executor
        self.tags = tags or ([executor, "openfoam"] if executor in {"docker", "slurm"} else ["local"])
        self.cpus = max(1, int(cpus))
        self.memory_gb = max(1, int(memory_gb))
        self.docker_images = docker_images or ["opencfd/openfoam-default:2406"]
        self.slurm_config = slurm_config or {}
        self.poll_interval_s = max(0.2, float(poll_interval_s))
        self._external_client = client
        self.worker_id: str | None = None
        self.stop_event = threading.Event()

    def _headers(self) -> dict[str, str]:
        h = {"X-Talos-Request": "1"}
        if self.token:
            h["Authorization"] = f"Bearer {self.token}"
        if self.worker_secret:
            h["X-Talos-Worker-Secret"] = self.worker_secret
        return h

    def _client(self) -> httpx.Client:
        if self._external_client is not None:
            return self._external_client
        return httpx.Client(base_url=self.origin, timeout=60.0)

    def register(self) -> dict[str, Any]:
        c = self._client()
        close = self._external_client is None
        try:
            resp = c.post(
                "/api/workers/register",
                json={
                    "worker_id": self.worker_id,
                    "name": self.name,
                    "executor": self.executor,
                    "tags": self.tags,
                    "cpus": self.cpus,
                    "memory_gb": self.memory_gb,
                    "docker_images": self.docker_images,
                },
                headers=self._headers(),
            )
            resp.raise_for_status()
            data = resp.json()
            self.worker_id = data["worker"]["id"]
            return data
        finally:
            if close:
                c.close()

    def poll_once(self) -> dict[str, Any] | None:
        if not self.worker_id:
            self.register()
        c = self._client()
        close = self._external_client is None
        try:
            resp = c.post(
                "/api/workers/poll",
                json={"worker_id": self.worker_id},
                headers=self._headers(),
            )
            resp.raise_for_status()
            return resp.json().get("job")
        finally:
            if close:
                c.close()

    def _sync_repo_to_workspace(
        self,
        repo_name: str,
        rev: str | None,
        work_root: Path,
    ) -> TalosRepository:
        """Pull target snapshot from the server into a warm local CAS cache and check out an isolated worktree."""
        cache_repo_dir = self.cache_dir / "repos" / repo_name
        repo_url = f"{self.origin}/{repo_name}"
        backend = HttpRemoteBackend(repo_url, token=self.token)
        if not (cache_repo_dir / ".talos").is_dir():
            cache_repo_dir.mkdir(parents=True, exist_ok=True)
            cache_repo = TalosRepository.init(cache_repo_dir)
        else:
            cache_repo = TalosRepository.open(cache_repo_dir)

        # Pull branch refs / target snapshot into warm cache
        meta = backend.repo_metadata()
        branch_to_pull = meta.get("default_branch", "main")
        for b in meta.get("branches", []):
            if rev and b.get("target") == rev:
                branch_to_pull = b["name"]
                break
        try:
            backend.pull_branch(cache_repo, branch_to_pull, lazy=False)
        except (RuntimeError, ValueError, OSError):
            for b in meta.get("branches", []):
                try:
                    backend.pull_branch(cache_repo, b["name"], lazy=False)
                except (RuntimeError, ValueError, OSError):
                    continue

        # Copy warm CAS into isolated scratch workspace
        scratch_dir = work_root / "workspace"
        scratch_dir.mkdir(parents=True, exist_ok=True)
        shutil.copytree(cache_repo_dir / ".talos", scratch_dir / ".talos")
        scratch = TalosRepository.open(scratch_dir)
        target_rev = rev or branch_to_pull
        scratch.checkout(target_rev, force=True)
        return scratch

    def execute_job(self, job: dict[str, Any], *, local_repo_root: Path | None = None) -> dict[str, Any]:
        """Execute a leased job end-to-end, streaming heartbeats, logs, and telemetry back to the control plane."""
        run_id = job["run_id"]
        repo_name = job["repo"]
        lease_token = job["lease_token"]
        cancel_event = threading.Event()
        hb_stop = threading.Event()
        c = self._client()
        close = self._external_client is None

        def _post_events(events: list[dict[str, Any]], log_lines: list[str]) -> None:
            if not events and not log_lines:
                return
            try:
                r = c.post(
                    f"/api/workers/jobs/{run_id}/events",
                    json={"lease_token": lease_token, "events": events, "log_lines": log_lines},
                    headers=self._headers(),
                )
                if r.is_success and r.json().get("cancel_requested"):
                    cancel_event.set()
            except (httpx.HTTPError, OSError):
                pass

        def _hb_loop() -> None:
            while not hb_stop.wait(timeout=2.0):
                try:
                    r = c.post(
                        f"/api/workers/{self.worker_id}/heartbeat",
                        json={"run_id": run_id, "lease_token": lease_token},
                        headers=self._headers(),
                    )
                    if r.is_success and r.json().get("cancel_requested"):
                        cancel_event.set()
                except (httpx.HTTPError, OSError):
                    pass

        hb_thread = threading.Thread(target=_hb_loop, daemon=True)
        hb_thread.start()

        state = "completed"
        report_dict: dict[str, Any] | None = None
        error_msg: str | None = None
        atr_units: float | None = None
        passed: bool | None = None
        deriv_keys: list[str] = []

        try:
            with TemporaryDirectory(prefix=f"talos-wrk-{run_id[:8]}-", dir=self.cache_dir) as tmp_str:
                tmp_root = Path(tmp_str)
                if local_repo_root is not None:
                    scratch_dir = tmp_root / "workspace"
                    shutil.copytree(local_repo_root / ".talos", scratch_dir / ".talos")
                    scratch = TalosRepository.open(scratch_dir)
                    if job.get("rev"):
                        scratch.checkout(job["rev"], force=True)
                else:
                    scratch = self._sync_repo_to_workspace(repo_name, job.get("rev"), tmp_root)

                cfg = (
                    PipelineConfig.model_validate(job["config"])
                    if job.get("config")
                    else None
                )

                def _on_event(kind: str, meta: dict[str, Any]) -> None:
                    if kind == "computed" and meta.get("derivation_key"):
                        deriv_keys.append(str(meta["derivation_key"]))
                    if kind != "done":
                        _post_events(
                            [
                                {
                                    "type": kind,
                                    "level": "stage" if meta.get("stage") else kind,
                                    "message": str(meta.get("message") or f"{meta.get('stage', 'Stage')}: {kind}"),
                                    "timestamp": _now_iso(),
                                    "meta": meta,
                                }
                            ],
                            [],
                        )

                def _on_log(line: str) -> None:
                    _post_events(
                        [
                            {
                                "type": "output",
                                "level": "output",
                                "message": line,
                                "timestamp": _now_iso(),
                                "meta": {},
                            }
                        ],
                        [line],
                    )

                def _on_telemetry(payload: dict[str, Any]) -> None:
                    _post_events(
                        [
                            {
                                "type": "telemetry",
                                "level": "telemetry",
                                "message": f"Telemetry iter={payload.get('iteration')}",
                                "timestamp": _now_iso(),
                                "meta": payload,
                            }
                        ],
                        [],
                    )

                runtime = WorkerRuntime(
                    run_id=run_id,
                    log=_on_log,
                    emit_telemetry=_on_telemetry,
                    cancel=cancel_event,
                    work_dir=tmp_root / "work",
                    docker_policy={
                        "enabled": self.executor in {"docker", "slurm"},
                        "available": True,
                        "images": self.docker_images,
                        "max_cpus": self.cpus,
                        "max_memory_gb": self.memory_gb,
                        "max_minutes": 120,
                    },
                    executor=self.executor,
                    slurm_config=self.slurm_config,
                )
                req_data = job.get("request") or {}
                commit_msg = req_data.get("commit_message")
                if not commit_msg and isinstance(req_data.get("commit"), dict):
                    commit_msg = req_data["commit"].get("message") or f"Remote study ({job['profile']})"

                report = run_pipeline(
                    scratch,
                    profile=job["profile"],
                    config=cfg,
                    actor_type=job.get("actor_type") or "human",
                    actor_id=job.get("actor") or "worker",
                    commit_message=commit_msg if job.get("branch") else None,
                    on_event=_on_event,
                    cancel=cancel_event,
                    runtime=runtime,
                )
                report_dict = report.to_dict()
                atr_units = float(report.total_atr_units)
                passed = bool(report.passed)

                # Push newly created snapshot / CAS artifacts back to server when committing to a branch
                if local_repo_root is None and job.get("branch") and report.snapshot_id:
                    backend = HttpRemoteBackend(f"{self.origin}/{repo_name}", token=self.token)
                    scratch.compare_and_swap_branch(job["branch"], job.get("rev"), report.snapshot_id)
                    backend.push_branch(scratch, job["branch"])
        except RunCancelledError as exc:
            state = "cancelled"
            error_msg = str(exc) or "Run cancelled."
        except (RuntimeError, ValueError, FileNotFoundError, OSError) as exc:
            state = "failed"
            error_msg = str(exc)
        finally:
            hb_stop.set()
            hb_thread.join(timeout=2.0)

        try:
            comp = c.post(
                f"/api/workers/jobs/{run_id}/complete",
                json={
                    "lease_token": lease_token,
                    "state": state,
                    "report": report_dict,
                    "error": error_msg,
                    "atr_units": atr_units,
                    "passed": passed,
                    "derivation_keys": deriv_keys,
                },
                headers=self._headers(),
            )
            comp.raise_for_status()
            return comp.json()
        finally:
            if close:
                c.close()

    def run_forever(self, *, once: bool = False) -> int:
        self.register()
        completed = 0
        while not self.stop_event.is_set():
            job = self.poll_once()
            if job is not None:
                self.execute_job(job)
                completed += 1
                if once:
                    break
            else:
                if once:
                    break
                self.stop_event.wait(timeout=self.poll_interval_s)
        return completed
