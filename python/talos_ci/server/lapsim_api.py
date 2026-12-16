"""Interactive Rust lap-time preview and CSV/GPX track import endpoints."""

from __future__ import annotations

import json
from pathlib import PurePosixPath
from typing import Any

import yaml
from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci._optional import MissingExtraError, require_extra
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.commits import CommitPlan, commit_changes
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import branch_name, protect_branch
from talos_ci.track_tools import load_track_spec
from talos_ci.vcs import builtin_circuits, simulate_custom_track, simulate_suite

router = APIRouter(prefix="/api/repos/{repo}", tags=["lapsim"])

DEFAULT_AERO_MAP: dict[str, Any] = {
    "reference_area_m2": 1.1,
    "cl": -2.4,
    "cd": 1.05,
    "front_balance_pct": 45.0,
}


class LapSimPreviewRequest(BaseModel):
    rev: str = "HEAD"
    vehicle_yaml: str | None = None
    vehicle_path: str | None = None
    circuits: list[str] = Field(default_factory=lambda: ["fsae_skidpad", "fsae_accel", "fsae_autocross"])
    custom_track_spec: dict[str, Any] | None = None
    custom_track_path: str | None = None
    aero_map: dict[str, Any] | None = None


class TrackImportRequest(BaseModel):
    filename: str = Field(min_length=1, max_length=128)
    content: str = Field(min_length=1, max_length=5_000_000)
    name: str | None = Field(default=None, max_length=64)
    closed_loop: bool = True
    commit_branch: str | None = None
    parent: str | None = None
    target_path: str | None = None


def _require_lapsim() -> None:
    try:
        require_extra("lapsim")
    except MissingExtraError as exc:
        raise HTTPException(503, str(exc)) from exc


def _load_latest_aero_map(repository, rev: str) -> dict[str, Any]:
    for candidate in ("build/aero_map.json", "results/aero_map.json"):
        try:
            raw = repository.read_snapshot_file(rev, candidate)
            data = json.loads(raw.decode("utf-8"))
            if isinstance(data, dict):
                return data
        except (RuntimeError, ValueError, UnicodeDecodeError):
            continue
    return dict(DEFAULT_AERO_MAP)


@router.post("/lapsim/preview")
def preview_lapsim(
    repo: str,
    body: LapSimPreviewRequest,
    repository: Repository,
) -> dict[str, Any]:
    _require_lapsim()
    from talos_ci.workers.lapsim import vehicle_yaml_to_lapsim_params

    try:
        if body.vehicle_yaml is not None:
            veh_cfg = yaml.safe_load(body.vehicle_yaml) or {}
        elif body.vehicle_path:
            raw_v = repository.read_snapshot_file(body.rev, body.vehicle_path)
            veh_cfg = yaml.safe_load(raw_v.decode("utf-8")) or {}
        else:
            try:
                raw_v = repository.read_snapshot_file(body.rev, "params/vehicle.yaml")
                veh_cfg = yaml.safe_load(raw_v.decode("utf-8")) or {}
            except RuntimeError:
                veh_cfg = {}
        veh_params = vehicle_yaml_to_lapsim_params(veh_cfg)
        aero_map = body.aero_map or _load_latest_aero_map(repository, body.rev)

        results: list[dict[str, Any]] = []
        builtin_set = set(builtin_circuits())
        if body.custom_track_spec is not None:
            results.append(simulate_custom_track(body.custom_track_spec, veh_params, aero_map))
        elif body.custom_track_path:
            raw_t = repository.read_snapshot_file(body.rev, body.custom_track_path)
            spec = load_track_spec(raw_t, PurePosixPath(body.custom_track_path).name)
            results.append(simulate_custom_track(spec, veh_params, aero_map))
        else:
            builtins = [c for c in body.circuits if c in builtin_set]
            customs = [c for c in body.circuits if c not in builtin_set]
            if builtins:
                results.extend(simulate_suite(builtins, veh_params, aero_map))
            for cpath in customs:
                raw_t = repository.read_snapshot_file(body.rev, cpath)
                spec = load_track_spec(raw_t, PurePosixPath(cpath).name)
                results.append(simulate_custom_track(spec, veh_params, aero_map))
    except (RuntimeError, ValueError, yaml.YAMLError, UnicodeDecodeError) as exc:
        raise HTTPException(422, str(exc)) from exc

    summaries = [
        {
            "circuit": r["circuit"],
            "category": r["category"],
            "track_length_m": round(float(r["track_length_m"]), 2),
            "lap_time_s": round(float(r["lap_time_s"]), 4),
            "sector_times_s": [round(float(s), 4) for s in r["sector_times_s"]],
            "top_speed_kmh": round(float(r["top_speed_ms"]) * 3.6, 2),
            "avg_speed_kmh": round(float(r["avg_speed_ms"]) * 3.6, 2),
            "max_lat_g": round(float(r["max_lat_g"]), 3),
            "max_brake_g": round(float(r["max_brake_g"]), 3),
            "points": [
                [round(float(pt["x_m"]), 2), round(float(pt["y_m"]), 2)]
                for pt in r["trace"][:: max(1, len(r["trace"]) // 180)]
            ],
        }
        for r in results
    ]
    return {"vehicle": veh_params, "results": summaries, "builtin_circuits": builtin_circuits()}


@router.post("/tracks/import")
def import_track(
    repo: str,
    body: TrackImportRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    _require_lapsim()
    from talos_ci.workers.lapsim import vehicle_yaml_to_lapsim_params

    try:
        spec = load_track_spec(
            body.content.encode("utf-8"),
            body.filename,
            name=body.name,
            closed_loop=body.closed_loop,
        )
        # Validate immediately through Rust talos-lapsim!
        sim = simulate_custom_track(spec, vehicle_yaml_to_lapsim_params({}), DEFAULT_AERO_MAP)
    except (RuntimeError, ValueError, yaml.YAMLError) as exc:
        raise HTTPException(422, str(exc)) from exc

    committed: dict[str, Any] | None = None
    if body.commit_branch:
        role = require_repo_role(request, user, repo, "write")
        branch = branch_name(body.commit_branch)
        protect_branch(branch, role)
        out_path = (
            body.target_path.strip().lstrip("/")
            if body.target_path and body.target_path.strip()
            else f"tracks/{spec['name']}.json"
        )
        work_dir = request.app.state.projects.settings.effective_work_dir
        res = commit_changes(
            repository,
            CommitPlan(
                branch=branch,
                parent=body.parent,
                actor=user.username,
                author=user.commit_author,
                message=f"Import custom track {spec['name']} ({body.filename})",
                files_to_write={out_path: (json.dumps(spec, indent=2) + "\n").encode("utf-8")},
                allow_replace=True,
                require_all_staged=False,
                work_dir=work_dir,
            ),
        )
        committed = {"snapshot_id": res.snapshot_id, "branch": res.branch, "path": out_path}

    return {
        "track": spec,
        "preview": {
            "track_length_m": round(float(sim["track_length_m"]), 2),
            "baseline_lap_time_s": round(float(sim["lap_time_s"]), 4),
            "top_speed_kmh": round(float(sim["top_speed_ms"]) * 3.6, 2),
        },
        "committed": committed,
    }
