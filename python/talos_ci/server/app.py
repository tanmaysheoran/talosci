"""FastAPI + WebSocket backend for `talos ui` (PLAN.md §2.5) and static demo bundle exporter."""

from __future__ import annotations

import asyncio
import json
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import yaml
from fastapi import FastAPI, HTTPException, Query, WebSocket, WebSocketDisconnect
from fastapi.middleware.cors import CORSMiddleware
from fastapi.responses import FileResponse, PlainTextResponse
from fastapi.staticfiles import StaticFiles
from pydantic import BaseModel, ValidationError

from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import load_pipeline_config
from talos_ci.report.analysis import (
    build_audit_summary,
    build_dag_view,
    build_enriched_diff,
)
from talos_ci.report.builder import generate_review_report
from talos_ci.vcs import TalosRepository


class RunPipelineRequest(BaseModel):
    profile: str = "fast"
    commit_message: str | None = None
    actor_type: str = "human"
    max_atr_units: float | None = None


class _LogBroadcaster:
    """In-memory pub/sub for streaming live pipeline run logs over WebSocket."""

    def __init__(self) -> None:
        self._clients: set[WebSocket] = set()
        self._history: list[dict[str, Any]] = []

    async def connect(self, ws: WebSocket) -> None:
        await ws.accept()
        self._clients.add(ws)
        for event in self._history[-60:]:
            await ws.send_json(event)

    def disconnect(self, ws: WebSocket) -> None:
        self._clients.discard(ws)

    async def publish(self, level: str, message: str, meta: dict[str, Any] | None = None) -> None:
        event = {
            "timestamp": datetime.now(UTC).isoformat().replace("+00:00", "Z"),
            "level": level,
            "message": message,
            "meta": meta or {},
        }
        self._history.append(event)
        if len(self._history) > 250:
            self._history = self._history[-250:]
        stale: list[WebSocket] = []
        for ws in list(self._clients):
            try:
                await ws.send_json(event)
            except (RuntimeError, WebSocketDisconnect, OSError):
                stale.append(ws)
        for ws in stale:
            self._clients.discard(ws)


def _default_web_dist() -> Path:
    return Path(__file__).resolve().parents[3] / "web" / "dist"


def create_app(
    repo_path: str | Path = ".",
    *,
    static_dir: str | Path | None = None,
) -> FastAPI:
    """Create the FastAPI application wired to a Talos repository."""
    root = TalosRepository.open(repo_path).root
    app = FastAPI(
        title="TalosCI Engineering Review API",
        version="0.1.0",
        description="Version Control, 3D Geometry Diff, Simulation DAG & ATR Audit Platform.",
    )
    app.add_middleware(
        CORSMiddleware,
        allow_origins=["*"],
        allow_credentials=True,
        allow_methods=["*"],
        allow_headers=["*"],
    )

    broadcaster = _LogBroadcaster()

    def open_repo() -> TalosRepository:
        try:
            return TalosRepository.open(root)
        except RuntimeError as exc:
            raise HTTPException(status_code=500, detail=str(exc)) from exc

    @app.get("/api/health")
    def health() -> dict[str, Any]:
        return {"ok": True, "repo_root": str(root)}

    @app.get("/api/status")
    def api_status() -> dict[str, Any]:
        repo = open_repo()
        status = repo.status()
        branches = repo.branches()
        cfg_summary: dict[str, Any] | None = None
        cfg_file = repo.root / "talos.yaml"
        if cfg_file.is_file():
            try:
                cfg = load_pipeline_config(cfg_file)
                cfg_summary = {
                    "project": cfg.project.model_dump(),
                    "budgets": cfg.budgets.model_dump(),
                    "profiles": sorted(cfg.profiles.keys()),
                    "stages": cfg.topological_order(),
                }
            except (OSError, yaml.YAMLError, ValidationError, ValueError):
                cfg_summary = None
        return {
            "repo_root": str(repo.root),
            "status": status,
            "branches": branches,
            "pipeline": cfg_summary,
        }

    @app.get("/api/snapshots")
    def api_snapshots(
        branch: str | None = Query(default=None),
        limit: int = Query(default=50, ge=1, le=500),
    ) -> dict[str, Any]:
        repo = open_repo()
        try:
            entries = repo.log(rev=branch, limit=limit)
            branches = repo.branches()
        except RuntimeError as exc:
            raise HTTPException(status_code=404, detail=str(exc)) from exc
        return {
            "branch": branch,
            "branches": branches,
            "snapshots": entries,
        }

    @app.get("/api/diff")
    def api_diff(
        base: str = Query(..., description="Base revision (branch, tag, or snapshot ID)."),
        head: str = Query(..., description="Head revision (branch, tag, or snapshot ID)."),
        heatmap: bool = Query(default=True, description="Include Rust 3D Hausdorff heatmap samples."),
        traces: bool = Query(default=True, description="Include aligned speed/delta-t/G-G traces."),
        max_trace_points: int = Query(default=240, ge=32, le=1000),
    ) -> dict[str, Any]:
        repo = open_repo()
        try:
            return build_enriched_diff(
                repo,
                base,
                head,
                include_heatmap=heatmap,
                include_traces=traces,
                max_trace_points=max_trace_points,
            )
        except RuntimeError as exc:
            raise HTTPException(status_code=404, detail=str(exc)) from exc

    @app.get("/api/mesh/preview")
    def api_mesh_preview(
        rev: str = Query(..., description="Snapshot ref (branch, tag, or snapshot ID)."),
        path: str = Query(default="build/rear_wing.stl", description="Repo-relative STL path."),
        max_triangles: int = Query(default=40_000, ge=100, le=200_000),
    ) -> dict[str, Any]:
        """Decode interactive 3D preview mesh directly from Rust `mesh-cells-v1` GEOM cells."""
        repo = open_repo()
        try:
            return repo.mesh_preview_at_rev(rev, path, max_triangles=max_triangles)
        except RuntimeError as exc:
            raise HTTPException(status_code=404, detail=str(exc)) from exc

    @app.get("/api/dag")
    def api_dag(rev: str = Query(default="HEAD")) -> dict[str, Any]:
        repo = open_repo()
        try:
            return build_dag_view(repo, rev)
        except RuntimeError as exc:
            raise HTTPException(status_code=404, detail=str(exc)) from exc

    @app.get("/api/audit")
    def api_audit(
        limit: int = Query(default=100, ge=1, le=500),
        actor_type: str | None = Query(default=None),
    ) -> dict[str, Any]:
        repo = open_repo()
        return build_audit_summary(repo, limit=limit, actor_type=actor_type)

    @app.get("/api/report")
    def api_report(
        base: str = Query(...),
        head: str = Query(...),
        format: str = Query(default="markdown"),
    ) -> PlainTextResponse:
        repo = open_repo()
        fmt = "fsae_design" if format == "fsae_design" else "markdown"
        try:
            md = generate_review_report(repo, base, head, format=fmt)
        except RuntimeError as exc:
            raise HTTPException(status_code=404, detail=str(exc)) from exc
        return PlainTextResponse(md, media_type="text/markdown")

    @app.post("/api/run")
    async def api_run(req: RunPipelineRequest) -> dict[str, Any]:
        await broadcaster.publish(
            "info",
            f"Starting pipeline run (profile={req.profile}, actor={req.actor_type})",
        )

        def _exec_pipeline_on_worker_thread():
            worker_repo = TalosRepository.open(root)
            return run_pipeline(
                worker_repo,
                profile=req.profile,
                actor_type=req.actor_type,
                commit_message=req.commit_message,
                max_atr_units=req.max_atr_units,
            )

        try:
            report = await asyncio.to_thread(_exec_pipeline_on_worker_thread)
        except (RuntimeError, ValueError, FileNotFoundError) as exc:
            await broadcaster.publish("error", f"Pipeline run failed: {exc}")
            raise HTTPException(status_code=400, detail=str(exc)) from exc

        for st in report.stages:
            tag = "CACHE HIT" if st.cache_hit else "COMPUTED"
            await broadcaster.publish(
                "stage",
                f"[{st.stage}] {tag} ({st.wall_seconds * 1000.0:.1f} ms, {st.atr_units:.4f} AU)",
                {"stage": st.stage, "cache_hit": st.cache_hit, "derivation_id": st.derivation_id},
            )
        gs = report.gate_summary
        await broadcaster.publish(
            "done",
            f"Completed in {report.total_wall_seconds * 1000.0:.1f} ms — "
            f"gates: {gs['passed']} pass / {gs['warned']} warn / {gs['failed']} fail",
            {"passed": report.passed, "snapshot_id": report.snapshot_id},
        )
        return report.to_dict()

    @app.websocket("/ws/logs")
    async def ws_logs(websocket: WebSocket) -> None:
        await broadcaster.connect(websocket)
        try:
            while True:
                # Keep connection alive; echo ping/pong if client sends text
                msg = await websocket.receive_text()
                if msg == "ping":
                    await websocket.send_json({"level": "pong", "message": "pong"})
        except WebSocketDisconnect:
            broadcaster.disconnect(websocket)

    # Serve compiled React/Three.js frontend (`web/dist/`) when available
    dist = Path(static_dir) if static_dir is not None else _default_web_dist()
    if dist.is_dir() and (dist / "index.html").is_file():
        assets_dir = dist / "assets"
        if assets_dir.is_dir():
            app.mount("/assets", StaticFiles(directory=str(assets_dir)), name="assets")

        @app.get("/", include_in_schema=False)
        def serve_index() -> FileResponse:
            return FileResponse(dist / "index.html")

        @app.get("/{full_path:path}", include_in_schema=False)
        def serve_spa(full_path: str) -> FileResponse:
            candidate = dist / full_path
            if candidate.is_file():
                return FileResponse(candidate)
            return FileResponse(dist / "index.html")

    return app


def export_static_demo_json(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
    out_path: str | Path,
    *,
    max_preview_triangles: int = 30_000,
) -> Path:
    """Export a self-contained static demo bundle (including full 3D WebGL preview meshes
    for interactive orbit/heatmap inspection) so `web/dist/` runs on GitHub Pages with
    zero backend server required.
    """
    diff = build_enriched_diff(
        repo,
        base_ref,
        head_ref,
        include_heatmap=True,
        include_traces=True,
        max_trace_points=220,
    )
    status = repo.status()
    branches = repo.branches()
    snapshots = repo.log(rev=head_ref, limit=30)
    dag = build_dag_view(repo, head_ref)
    audit = build_audit_summary(repo, limit=100)
    report_md = generate_review_report(repo, base_ref, head_ref, format="markdown")
    report_fsae = generate_review_report(repo, base_ref, head_ref, format="fsae_design")

    cfg_summary: dict[str, Any] | None = None
    cfg_file = repo.root / "talos.yaml"
    if cfg_file.is_file():
        cfg = load_pipeline_config(cfg_file)
        cfg_summary = {
            "project": cfg.project.model_dump(),
            "budgets": cfg.budgets.model_dump(),
            "profiles": sorted(cfg.profiles.keys()),
            "stages": cfg.topological_order(),
        }

    # Include real interactive 3D triangle mesh geometries (decoded from mesh-cells-v1 GEOM cells!)
    # Compact floats to 3 decimals to keep static JSON fast to load while visually lossless in mm.
    meshes: dict[str, dict[str, Any]] = {}
    for mpath in diff.get("mesh_paths", []):
        entry: dict[str, Any] = {}
        for label, ref in (("base", base_ref), ("head", head_ref)):
            try:
                pm = repo.mesh_preview_at_rev(ref, mpath, max_triangles=max_preview_triangles)
                pm["positions"] = [round(v, 3) for v in pm["positions"]]
                pm["normals"] = [round(v, 4) for v in pm["normals"]]
                entry[label] = pm
            except RuntimeError:
                pass
        if entry:
            meshes[mpath] = entry

    bundle = {
        "mode": "static_demo",
        "generated_at": datetime.now(UTC).isoformat().replace("+00:00", "Z"),
        "default_base": base_ref,
        "default_head": head_ref,
        "status": {
            "repo_root": str(repo.root),
            "status": status,
            "branches": branches,
            "pipeline": cfg_summary,
        },
        "snapshots": {
            "branch": head_ref,
            "branches": branches,
            "snapshots": snapshots,
        },
        "diff": diff,
        "meshes": meshes,
        "dag": dag,
        "audit": audit,
        "report_markdown": report_md,
        "report_fsae_design": report_fsae,
    }

    dest = Path(out_path)
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(bundle, separators=(",", ":")))
    return dest
