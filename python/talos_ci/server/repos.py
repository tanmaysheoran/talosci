"""Repo-scoped review, history, and analysis routes."""

import shutil
import sqlite3
from pathlib import Path
from typing import Any

import yaml
from fastapi import APIRouter, HTTPException, Query, Request
from fastapi.responses import PlainTextResponse
from pydantic import BaseModel, Field, ValidationError

from talos_ci._native import parse_cutoff
from talos_ci._optional import MissingExtraError
from talos_ci.cad_tools import ensure_step_cache, is_step_path, stl_file_to_preview_dict
from talos_ci.pipeline.schema import load_pipeline_config
from talos_ci.report.analysis import (
    build_audit_summary,
    build_dag_view,
    build_enriched_diff,
    explain_gate_failures,
)
from talos_ci.report.builder import generate_review_report, report_formats
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.collab_store import CollabStore
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import repo_lock
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/repos/{repo}", tags=["repos"])


def pipeline_summary(repo: TalosRepository, rev: str | None = None) -> dict[str, Any] | None:
    from talos_ci.pipeline.schema import load_snapshot_pipeline_config

    try:
        cfg = (
            load_pipeline_config(repo.root / "talos.yaml")
            if rev is None
            else load_snapshot_pipeline_config(repo, rev)
        )
        if cfg is None:
            return None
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
    path: str | None = None,
    author: str | None = None,
    since: str | None = None,
    grep: str | None = None,
    limit: int = Query(default=50, ge=1, le=500),
) -> dict[str, Any]:
    try:
        since = parse_cutoff(since) if since else None
    except ValueError as exc:
        raise HTTPException(422, str(exc)) from exc
    try:
        entries = repository.log(rev=branch, limit=limit, paths=[path] if path else None,
                                 author=author, since=since, grep=grep)
        for entry in entries:
            entry["rewrites"] = repository.rewrite_info(entry["id"])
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
    quality: str = "standard",
    part: str | None = None,
) -> dict[str, Any]:
    try:
        if is_step_path(path):
            snapshot = repository.get_snapshot(rev)["id"]
            cache_dir, manifest = ensure_step_cache(repository, snapshot, path, quality=quality)
            target_stl = cache_dir / "combined.stl"
            if part:
                matched = next((p for p in manifest.get("parts", []) if p.get("id") == part or p.get("name") == part), None)
                if matched is None:
                    raise HTTPException(404, f"Assembly part not found: {part}")
                target_stl = cache_dir / matched["stl_file"]
            return stl_file_to_preview_dict(target_stl, max_triangles=max_triangles)
        return repository.mesh_preview_at_rev(rev, path, max_triangles=max_triangles)
    except HTTPException:
        raise
    except (FileNotFoundError, RuntimeError, ValueError, OSError) as exc:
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
    fmt = format if format in {"fsae_design", *report_formats()} else "markdown"
    try:
        report = generate_review_report(repository, base, head, format=fmt)
    except MissingExtraError as exc:
        raise HTTPException(503, str(exc)) from exc
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc
    return PlainTextResponse(report, media_type="text/markdown")


def _dir_bytes(path: Path) -> int:
    if not path.is_dir():
        return 0
    total = 0
    for child in path.rglob("*"):
        if child.is_file():
            try:
                total += child.stat().st_size
            except OSError:
                pass
    return total


def _pinned_snapshots(request: Request, repository: TalosRepository) -> list[str]:
    try:
        roots = set(CollabStore(repository.root).open_pr_snapshots())
        roots.update(request.app.state.jobs.store(repository.root).active_run_snapshots())
    except (OSError, sqlite3.Error) as exc:
        raise HTTPException(409, f"Could not read garbage collection roots: {exc}") from exc
    return sorted(roots)


class MeshSettings(BaseModel, extra="forbid", strict=True):
    gpu: bool | None
    ugrid: bool
    polymesh_delta: bool


def _mesh_settings(repository: TalosRepository) -> dict[str, bool | None]:
    return {
        "gpu": repository.local_gpu_preference(),
        "machine_gpu": repository.config_get("compute.gpu", global_only=True) == "true",
        "ugrid": repository.config_get("codec.ugrid") == "true",
        "polymesh_delta": repository.config_get("codec.polymesh_delta") == "true",
    }


@router.get("/settings/compute")
def get_mesh_settings(
    repo: str, repository: Repository, request: Request, user: CurrentUser
) -> dict[str, bool | None]:
    require_repo_role(request, user, repo, "admin")
    return _mesh_settings(repository)


@router.put("/settings/compute")
def save_mesh_settings(
    repo: str, body: MeshSettings, repository: Repository, request: Request, user: CurrentUser
) -> dict[str, bool | None]:
    require_repo_role(request, user, repo, "admin")
    with repo_lock(repository):
        repository.configure_mesh(**body.model_dump())
        return _mesh_settings(repository)


class GcRequest(BaseModel):
    dry_run: bool = False
    prune_now: bool = False
    confirmed: bool = False
    prune_runs: bool = False
    keep_last_runs: int = Field(default=50, ge=0, le=500)
    max_run_age_days: int = Field(default=30, ge=0, le=3650)
    clear_cad_cache: bool = False


@router.get("/storage")
def api_storage(
    repo: str,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    talos_dir = repository.root / ".talos"
    chunks_b = _dir_bytes(talos_dir / "store" / "chunks")
    objects_b = _dir_bytes(talos_dir / "store" / "objects")
    cad_b = _dir_bytes(talos_dir / "workbench" / "cad-cache")
    logs_b = _dir_bytes(talos_dir / "workbench" / "runs")
    with repo_lock(repository):
        extra_roots = _pinned_snapshots(request, repository)
        try:
            gc_preview = repository.gc(dry_run=True, extra_roots=extra_roots)
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
    return {
        "cas_chunks_bytes": chunks_b,
        "cas_objects_bytes": objects_b,
        "cad_cache_bytes": cad_b,
        "run_logs_bytes": logs_b,
        "total_bytes": chunks_b + objects_b + cad_b + logs_b,
        "pinned_snapshot_count": len(extra_roots),
        "gc_dry_run": gc_preview,
    }


@router.post("/gc")
def api_gc(
    repo: str,
    body: GcRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "admin")
    with repo_lock(repository):
        extra_roots = _pinned_snapshots(request, repository)
        try:
            gc_rep = repository.gc(
                dry_run=body.dry_run,
                extra_roots=extra_roots,
                prune_now=body.prune_now,
                confirmed=body.confirmed,
            )
        except RuntimeError as exc:
            raise HTTPException(409, str(exc)) from exc
    pruned = 0
    if not body.dry_run and body.prune_runs:
        pruned = request.app.state.jobs.store(repository.root).prune_runs(
            keep_last=body.keep_last_runs,
            max_age_days=body.max_run_age_days,
        )
    cad_cleared = 0
    if not body.dry_run and body.clear_cad_cache:
        cad_dir = repository.root / ".talos" / "workbench" / "cad-cache"
        cad_cleared = _dir_bytes(cad_dir)
        shutil.rmtree(cad_dir, ignore_errors=True)
    return {
        "dry_run": body.dry_run,
        "gc": gc_rep,
        "pruned_runs": pruned,
        "cad_cache_bytes_cleared": cad_cleared,
    }
