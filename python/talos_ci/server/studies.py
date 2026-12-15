"""Ad-hoc CFD study endpoint (`POST /api/repos/{repo}/studies`) for STLs and OpenFOAM cases."""

from __future__ import annotations

import re
from pathlib import PurePosixPath
from typing import Any, Literal
from uuid import uuid4

import yaml
from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.pipeline.schema import (
    BudgetsConfig,
    GateConfig,
    PipelineConfig,
    ProjectConfig,
    StageConfig,
)
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.projects import Repository, read_project_meta
from talos_ci.server.runs import JobManager, RunRequest, check_worker_policy, enforce_run_quota
from talos_ci.server.workspaces import branch_name, protect_branch, safe_path
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/repos/{repo}", tags=["studies"])

_STEM_SAFE = re.compile(r"[^a-zA-Z0-9_.-]+")


class StudySpec(BaseModel):
    kind: Literal["stl_cfd", "openfoam_case"] = "stl_cfd"
    path: str = Field(min_length=1)
    freestream_ms: float = Field(default=25.0, gt=0, le=500)
    max_iterations: int = Field(default=300, ge=10, le=50000)
    cpus: int = Field(default=2, ge=1, le=64)
    memory_gb: int = Field(default=4, ge=1, le=256)
    stl_units: Literal["auto", "mm", "cm", "m", "in"] = "auto"
    mesh_preset: Literal["coarse", "standard", "fine"] = "standard"
    domain_mode: Literal["full", "half_car_y0"] = "full"
    moving_ground: bool = True
    init_potential: bool = True
    docker_image: str | None = None
    dry_run: bool = False
    n_procs: int | None = Field(default=None, ge=1, le=64)


class StudyCommitOptions(BaseModel):
    branch: str | None = None
    message: str | None = Field(default=None, max_length=4096)


class StudyRequest(BaseModel):
    rev: str = "HEAD"
    study: StudySpec
    commit: StudyCommitOptions | None = None
    actor_type: Literal["human", "ci", "agent"] = "human"
    max_atr_units: float | None = Field(default=None, ge=0, allow_inf_nan=False)


def _safe_stem(path: str) -> str:
    clean = path.strip("/")
    name = PurePosixPath(clean).stem if clean else "case"
    return _STEM_SAFE.sub("-", name).strip("-") or "study"


def _load_project_defaults(repo: TalosRepository, snapshot_id: str) -> tuple[ProjectConfig, BudgetsConfig]:
    try:
        raw = repo.read_snapshot_file(snapshot_id, "talos.yaml")
        cfg = PipelineConfig.model_validate(yaml.safe_load(raw.decode("utf-8")) or {})
        return cfg.project, cfg.budgets
    except (RuntimeError, ValueError, OSError, UnicodeDecodeError):
        meta = read_project_meta(repo.root)
        reg = str(meta.get("regulation_profile") or "fsae-2026")
        return ProjectConfig(name=repo.root.name, regulation_profile=reg), BudgetsConfig()


def build_study_config(
    repo: TalosRepository,
    snapshot_id: str,
    spec: StudySpec,
    *,
    default_image: str = "opencfd/openfoam-default:2406",
) -> PipelineConfig:
    """Build a single-stage `PipelineConfig` for an STL CFD study or OpenFOAM case study."""
    project_cfg, budgets_cfg = _load_project_defaults(repo, snapshot_id)
    stem = _safe_stem(spec.path)
    image = spec.docker_image or default_image

    if spec.kind == "stl_cfd":
        out_dir = f"results/cfd/{stem}"
        stage = StageConfig(
            worker="openfoam_simplefoam",
            inputs={"mesh": spec.path.lstrip("/")},
            params={
                "freestream_ms": spec.freestream_ms,
                "max_iterations": spec.max_iterations,
                "cpus": spec.cpus,
                "memory_gb": spec.memory_gb,
                "n_procs": spec.n_procs or 1,
                "stl_units": spec.stl_units,
                "mesh_preset": spec.mesh_preset,
                "domain_mode": spec.domain_mode,
                "moving_ground": spec.moving_ground,
                "init_potential": spec.init_potential,
                "docker_image": image,
                "dry_run": spec.dry_run,
            },
            outputs={
                "polar": f"{out_dir}/polar.json",
                "residuals": f"{out_dir}/residuals.json",
                "surface_field": f"{out_dir}/surface_field.json",
            },
        )
        gates = [
            GateConfig(
                name="cfd_converged",
                stage="aero",
                assert_expr="metrics.converged == true",
                severity="warn",
            )
        ]
        return PipelineConfig(
            version=1,
            project=project_cfg,
            budgets=budgets_cfg,
            profiles={"cfd": {}},
            stages={"aero": stage},
            gates=gates,
        )

    # kind == "openfoam_case"
    case_rel = spec.path.strip("/")
    out_dir = f"results/openfoam/{stem}"
    stage = StageConfig(
        worker="openfoam_case",
        inputs={"case": case_rel or "."},
        params={
            "cpus": spec.cpus,
            "memory_gb": spec.memory_gb,
            "n_procs": spec.n_procs or spec.cpus,
            "docker_image": image,
            "dry_run": spec.dry_run,
        },
        outputs={
            "summary": f"{out_dir}/summary.json",
            "residuals": f"{out_dir}/residuals.json",
            "surface_field": f"{out_dir}/surface_field.json",
            "log": f"{out_dir}/run.log",
        },
    )
    gates = [
        GateConfig(
            name="case_completed",
            stage="cfd_case",
            assert_expr="metrics.converged == true",
            severity="warn",
        )
    ]
    return PipelineConfig(
        version=1,
        project=project_cfg,
        budgets=budgets_cfg,
        profiles={"cfd": {}},
        stages={"cfd_case": stage},
        gates=gates,
    )


@router.post("/studies", status_code=202)
async def start_study(
    repo: str,
    repository: Repository,
    body: StudyRequest,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    role = require_repo_role(request, user, repo, "write")
    manager: JobManager = request.app.state.jobs
    settings = request.app.state.projects.settings
    hosted = settings.mode != "local"
    docker_policy = getattr(request.app.state, "docker_capability", None)

    try:
        parent = repository.get_snapshot(body.rev)["id"]
        entries = repository.snapshot_tree(parent)["entries"]
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc

    clean_path = body.study.path.strip("/")
    if clean_path:
        try:
            safe_path(repository.root, clean_path)
        except ValueError as exc:
            raise HTTPException(400, str(exc)) from exc

    if body.study.kind == "stl_cfd":
        if not any(e["path"] == clean_path for e in entries):
            raise HTTPException(404, f"CAD model file not found at {body.rev}: {clean_path}")
    else:
        control_dict = f"{clean_path}/system/controlDict" if clean_path else "system/controlDict"
        if not any(e["path"] == control_dict for e in entries):
            raise HTTPException(
                404,
                f"OpenFOAM case directory must contain {control_dict} at {body.rev}.",
            )

    default_image = (docker_policy or {}).get("default_image") or settings.docker_images[0]
    cfg = build_study_config(repository, parent, body.study, default_image=default_image)
    pool = getattr(request.app.state, "worker_pool", None)
    workers_summary = pool.online_summary(settings.worker_execution_mode) if pool is not None else None
    check_worker_policy(
        cfg,
        "cfd",
        hosted=hosted,
        docker_policy=docker_policy,
        workers_summary=workers_summary,
    )

    cap = enforce_run_quota(request, repo, user, body.max_atr_units)

    commit_branch: str | None = None
    commit_message: str | None = None
    new_branch = False
    stem = _safe_stem(clean_path or "case")
    if body.commit is not None:
        if body.commit.branch:
            commit_branch = branch_name(body.commit.branch)
            existing = {b["name"] for b in repository.branches()}
            new_branch = commit_branch not in existing
        else:
            commit_branch = branch_name(f"study/{stem}-{uuid4().hex[:8]}")
            new_branch = True
        protect_branch(commit_branch, role, body.actor_type)
        commit_message = (
            body.commit.message.strip()
            if body.commit.message and body.commit.message.strip()
            else f"CFD study ({body.study.kind}): {clean_path or '.'}"
        )

    run_req = RunRequest(
        profile="cfd",
        rev=parent,
        commit_message=commit_message,
        actor_type=body.actor_type,
        max_atr_units=cap,
    )
    title = (
        f"CFD study · {PurePosixPath(clean_path).name}"
        if body.study.kind == "stl_cfd"
        else f"OpenFOAM case · {clean_path or repo}"
    )
    local_docker_ok = bool(docker_policy and docker_policy.get("enabled") and docker_policy.get("available"))
    uses_docker = not body.study.dry_run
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
        run_req,
        user.username,
        parent,
        commit_branch,
        working=False,
        hosted=hosted,
        kind="study",
        title=title,
        config=cfg,
        new_branch=new_branch,
        request_data=body.model_dump(),
        work_dir=settings.effective_work_dir,
        docker_policy=docker_policy,
        uses_docker=uses_docker,
        route_remote=route_remote,
    )
