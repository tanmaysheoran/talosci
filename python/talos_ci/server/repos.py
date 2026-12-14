"""Repo-scoped review, history, and analysis routes."""

from typing import Any

import yaml
from fastapi import APIRouter, HTTPException, Query, Request
from fastapi.responses import PlainTextResponse
from pydantic import ValidationError

from talos_ci.pipeline.schema import PipelineConfig, load_pipeline_config
from talos_ci.report.analysis import (
    build_audit_summary,
    build_dag_view,
    build_enriched_diff,
    explain_gate_failures,
)
from talos_ci.report.builder import generate_review_report
from talos_ci.server.projects import Repository
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/repos/{repo}", tags=["repos"])


def pipeline_summary(repo: TalosRepository, rev: str | None = None) -> dict[str, Any] | None:
    try:
        if rev is None:
            cfg = load_pipeline_config(repo.root / "talos.yaml")
        else:
            raw = repo.read_snapshot_file(rev, "talos.yaml")
            cfg = PipelineConfig.model_validate(yaml.safe_load(raw) or {})
        return {
            "project": cfg.project.model_dump(),
            "budgets": cfg.budgets.model_dump(),
            "profiles": sorted(cfg.profiles),
            "stages": cfg.topological_order(),
        }
    except (OSError, RuntimeError, yaml.YAMLError, ValidationError, ValueError):
        return None


@router.get("/status")
def api_status(repository: Repository, request: Request, repo: str) -> dict[str, Any]:
    hosted = request.app.state.projects.settings.mode != "local"
    status = repository.status()
    if hosted:
        for field in ("staged", "modified", "deleted", "untracked", "lazy_unhydrated", "conflicts"):
            status[field] = []
    return {
        "repo_root": repo if hosted else str(repository.root),
        "status": status,
        "branches": repository.branches(),
        "pipeline": pipeline_summary(repository, "HEAD" if hosted else None),
    }


@router.get("/snapshots")
def api_snapshots(
    repository: Repository,
    branch: str | None = None,
    limit: int = Query(default=50, ge=1, le=500),
) -> dict[str, Any]:
    try:
        entries = repository.log(rev=branch, limit=limit)
        branches = repository.branches()
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc
    return {"branch": branch, "branches": branches, "snapshots": entries}


@router.get("/diff")
def api_diff(
    repository: Repository,
    base: str,
    head: str,
    heatmap: bool = True,
    traces: bool = True,
    max_trace_points: int = Query(default=240, ge=32, le=1000),
) -> dict[str, Any]:
    try:
        return build_enriched_diff(
            repository, base, head, include_heatmap=heatmap,
            include_traces=traces, max_trace_points=max_trace_points,
        )
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.get("/mesh/preview")
def api_mesh_preview(
    repository: Repository,
    rev: str,
    path: str = "build/rear_wing.stl",
    max_triangles: int = Query(default=40_000, ge=100, le=200_000),
) -> dict[str, Any]:
    try:
        return repository.mesh_preview_at_rev(rev, path, max_triangles=max_triangles)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.get("/dag")
def api_dag(repository: Repository, rev: str = "HEAD") -> dict[str, Any]:
    try:
        return build_dag_view(repository, rev)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.get("/snapshot")
def snapshot(repository: Repository, rev: str = "HEAD") -> dict:
    try:
        return {"snapshot": repository.get_snapshot(rev), "derivations": repository.snapshot_derivations(rev)}
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.get("/lineage")
def lineage(repository: Repository, rev: str, target: str) -> dict:
    try:
        entries = repository.snapshot_tree(rev)["entries"]
        artifact = next((entry["artifact_id"] for entry in entries if entry["path"] == target), target)
        return {**repository.lineage(artifact), "ref": rev, "requested_target": target}
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.get("/gates")
def gates(repository: Repository, rev: str = "HEAD") -> dict:
    try:
        return explain_gate_failures(repository, rev)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc


@router.get("/audit")
def api_audit(
    repository: Repository,
    limit: int = Query(default=100, ge=1, le=500),
    actor_type: str | None = None,
) -> dict[str, Any]:
    return build_audit_summary(repository, limit=limit, actor_type=actor_type)


@router.get("/report")
def api_report(
    repository: Repository, base: str, head: str, format: str = "markdown"
) -> PlainTextResponse:
    fmt = "fsae_design" if format == "fsae_design" else "markdown"
    try:
        report = generate_review_report(repository, base, head, format=fmt)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc
    return PlainTextResponse(report, media_type="text/markdown")
