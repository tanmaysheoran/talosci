from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .runs import JobManager

from datetime import UTC, datetime
from typing import Any, Literal

from fastapi import HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.pipeline.schema import PipelineConfig
from talos_ci.server.admin import usage
from talos_ci.server.auth import User
from talos_ci.server.run_store import ACTIVE_STATES
from talos_ci.workers import get_worker_spec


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


