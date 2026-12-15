"""3D model analysis and STL normalization endpoints."""

from __future__ import annotations

from pathlib import Path, PurePosixPath
from tempfile import TemporaryDirectory
from typing import Any, Literal

import yaml
from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.cad_tools import (
    analyze_binary_stl_metrics,
    cad_capabilities,
    ensure_step_cache,
    is_step_path,
)
from talos_ci.pipeline.schema import PipelineConfig
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.commits import CommitPlan, commit_changes
from talos_ci.server.projects import Repository, read_project_meta
from talos_ci.server.workspaces import branch_name, protect_branch
from talos_ci.stl_tools import (
    UNIT_TO_MM,
    ascii_to_binary,
    scale_binary_stl,
    sniff_stl,
)
from talos_ci.vcs import TalosRepository
from talos_ci.workers.geometry import legality_margins
from talos_ci.workers.openfoam_common import (
    parse_control_dict,
    parse_u_patches,
    validate_solver_name,
)

router = APIRouter(prefix="/api/repos/{repo}/models", tags=["models"])


class NormalizeRequest(BaseModel):
    branch: str
    parent: str | None
    path: str
    convert_ascii: bool = True
    units: Literal["mm", "cm", "m", "in"] = "mm"
    message: str | None = Field(default=None, max_length=4096)


class ExportStlRequest(BaseModel):
    branch: str
    parent: str | None
    path: str
    output_path: str | None = None
    quality: Literal["draft", "standard", "fine"] = "standard"
    message: str | None = Field(default=None, max_length=4096)


def _resolve_regulation_config(repo: TalosRepository, snapshot_id: str) -> tuple[str, dict[str, Any] | None]:
    try:
        raw = repo.read_snapshot_file(snapshot_id, "talos.yaml")
        cfg = PipelineConfig.model_validate(yaml.safe_load(raw.decode("utf-8")) or {})
        custom = cfg.project.regulations.model_dump() if cfg.project.regulations is not None else None
        if cfg.project.regulation_profile:
            return cfg.project.regulation_profile, custom
    except (RuntimeError, ValueError, OSError, UnicodeDecodeError):
        return str(read_project_meta(repo.root).get("regulation_profile") or "fsae-2026"), None
    meta = read_project_meta(repo.root)
    if meta.get("regulation_profile"):
        return str(meta["regulation_profile"]), None
    return "fsae-2026", None


def _infer_unit_hint(
    bbox_min_mm: list[float],
    bbox_max_mm: list[float],
    legality: dict[str, Any],
) -> str | None:
    extents = [
        float(bbox_max_mm[i]) - float(bbox_min_mm[i])
        for i in range(3)
    ]
    largest = max(extents) if extents else 0.0
    if 0.0 < largest <= 10.0:
        return "meters"
    if legality.get("known") and legality.get("compliant") is False:
        scaled_min = [v * 25.4 for v in bbox_min_mm]
        scaled_max = [v * 25.4 for v in bbox_max_mm]
        in_check = legality_margins(scaled_min, scaled_max, legality["regulation_profile"])
        if in_check.get("compliant") is True:
            return "inches"
    return None


@router.get("/analysis")
def analyze_model(
    repo: str,
    path: str,
    repository: Repository,
    request: Request,
    rev: str = "HEAD",
    quality: Literal["draft", "standard", "fine"] = "standard",
) -> dict[str, Any]:
    try:
        snapshot = repository.get_snapshot(rev)["id"]
        tree = repository.snapshot_tree(snapshot)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc

    entry = next((item for item in tree["entries"] if item["path"] == path), None)
    if entry is None:
        raise HTTPException(404, f"File not found at {rev}: {path}")

    artifact_id = entry["artifact_id"]
    artifact = repository.get_artifact(artifact_id)
    sem = artifact.get("semantic_meta")
    content_hash = artifact.get("content_hash")
    size_bytes = int(artifact.get("size_bytes") or 0)

    storage: dict[str, Any] = {
        "size_bytes": size_bytes,
        "content_hash": content_hash,
        "encoding": None,
        "fallback_reason": None,
        "compression_ratio": None,
    }
    if content_hash:
        try:
            inspected = repository.mesh_inspect(content_hash)
            storage["encoding"] = inspected.get("encoding")
            storage["fallback_reason"] = inspected.get("fallback_reason")
            if inspected.get("compression_ratio") is not None:
                storage["compression_ratio"] = inspected["compression_ratio"]
            elif inspected.get("stored_bytes") and size_bytes:
                storage["compression_ratio"] = round(
                    size_bytes / max(1, int(inspected["stored_bytes"])), 3
                )
        except (RuntimeError, ValueError, OSError):
            storage["encoding"] = storage.get("encoding")

    reg_profile, custom_rules = _resolve_regulation_config(repository, snapshot)
    ext = PurePosixPath(path).suffix.lower()

    missing_reason: str | None = None
    dimensions: dict[str, float] | None = None
    mesh: dict[str, Any] | None = None
    legality: dict[str, Any] | None = None
    unit_hint: str | None = None
    cfd_blockers: list[str] = []
    cfd_warnings: list[str] = []
    cad_format: str = "stl"
    parts: list[dict[str, Any]] | None = None

    if is_step_path(path):
        cad_format = "iges" if ext in {".igs", ".iges"} else "step"
        cap = cad_capabilities()
        if not cap["step_enabled"]:
            missing_reason = "step_backend_missing"
            cfd_blockers.append(
                cap.get("reason") or "STEP CAD tessellation backend is not installed on this server."
            )
        else:
            try:
                cache_dir, manifest = ensure_step_cache(
                    repository, snapshot, path, quality=quality
                )
                sem = analyze_binary_stl_metrics(cache_dir / "combined.stl")
                parts = manifest.get("parts") or []
                storage["encoding"] = f"cad.{cad_format} (cached {quality})"
            except (RuntimeError, ValueError, OSError) as exc:
                missing_reason = "step_tessellation_failed"
                cfd_blockers.append(f"STEP tessellation failed: {exc}")

    if sem is None:
        if missing_reason is None:
            if ext != ".stl":
                missing_reason = "unsupported_format"
                cfd_blockers.append("Only binary STL or STEP/IGES models can be analyzed and meshed for CFD.")
            elif storage.get("fallback_reason") == "too_large":
                missing_reason = "too_large"
                cfd_blockers.append("Mesh exceeds maximum codec inspection size.")
            else:
                raw = repository.read_snapshot_file(snapshot, path)
                fmt, _ = sniff_stl(raw)
                if fmt == "ascii":
                    missing_reason = "ascii_stl"
                    cfd_warnings.append("ASCII STL lacks cached mesh metadata; convert to binary STL for instant analysis and faster meshing.")
                else:
                    missing_reason = "unsupported_format"
                    cfd_blockers.append("File is not a valid binary or ASCII STL.")
    else:
        bbox_min = [float(x) for x in sem.get("bbox_min_mm", [0.0, 0.0, 0.0])]
        bbox_max = [float(x) for x in sem.get("bbox_max_mm", [0.0, 0.0, 0.0])]
        chord_mm = round(bbox_max[0] - bbox_min[0], 3)
        span_mm = round(bbox_max[1] - bbox_min[1], 3)
        height_mm = round(bbox_max[2] - bbox_min[2], 3)
        dimensions = {
            "chord_mm": chord_mm,
            "span_mm": span_mm,
            "height_mm": height_mm,
        }
        tri_count = int(sem.get("triangle_count", 0))
        non_finite = int(sem.get("non_finite_count", 0))
        watertight = bool(sem.get("watertight", False))

        mesh = {
            "triangle_count": tri_count,
            "vertex_count": int(sem.get("vertex_count", 0)),
            "watertight": watertight,
            "bbox_min_mm": bbox_min,
            "bbox_max_mm": bbox_max,
            "surface_area_mm2": float(sem.get("surface_area_mm2", 0.0)),
            "volume_cm3": float(sem.get("volume_cm3", 0.0)),
            "frontal_area_m2": float(sem.get("frontal_area_m2", 0.0)),
            "degenerate_count": int(sem.get("degenerate_count", 0)),
            "duplicate_count": int(sem.get("duplicate_count", 0)),
            "non_finite_count": non_finite,
        }
        legality = legality_margins(
            bbox_min,
            bbox_max,
            reg_profile,
            custom_rules=custom_rules,
            frontal_area_m2=float(sem.get("frontal_area_m2", 0.0)),
        )
        unit_hint = _infer_unit_hint(bbox_min, bbox_max, legality)

        if tri_count <= 0:
            cfd_blockers.append("Model contains zero triangles.")
        if non_finite > 0:
            cfd_blockers.append(f"Model contains {non_finite} non-finite coordinates.")
        if not watertight:
            cfd_warnings.append("Mesh is not watertight (open edges may affect snappyHexMesh volume meshing).")
        if unit_hint == "meters":
            cfd_warnings.append("Bounding box is ≤10 units — geometry may be in meters instead of millimeters.")
        elif unit_hint == "inches":
            cfd_warnings.append("Geometry fits the regulation envelope only when scaled from inches (×25.4).")

    docker_cap = getattr(request.app.state, "docker_capability", None)
    if docker_cap is not None and (not docker_cap.get("enabled") or not docker_cap.get("available")):
        cfd_warnings.append(docker_cap.get("reason") or "Docker CFD workers are not enabled on this server.")

    return {
        "rev": snapshot,
        "path": path,
        "artifact_id": artifact_id,
        "cad_format": cad_format,
        "tessellation_quality": quality if is_step_path(path) else None,
        "parts": parts,
        "missing_reason": missing_reason,
        "mesh": mesh,
        "dimensions": dimensions,
        "storage": storage,
        "unit_hint": unit_hint,
        "regulation_profile": reg_profile,
        "legality": legality,
        "cfd": {
            "ready": len(cfd_blockers) == 0,
            "blockers": cfd_blockers,
            "warnings": cfd_warnings,
        },
    }


@router.post("/normalize", status_code=201)
def normalize_model(
    repo: str,
    body: NormalizeRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    if PurePosixPath(body.path).suffix.lower() != ".stl":
        raise HTTPException(400, "Only .stl files can be normalized.")
    if not body.parent:
        raise HTTPException(400, "A parent snapshot is required to normalize an existing model.")

    try:
        raw = repository.read_snapshot_file(body.parent, body.path)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc

    scale = UNIT_TO_MM[body.units]
    work_dir = request.app.state.projects.settings.effective_work_dir
    if work_dir is not None:
        work_dir.mkdir(parents=True, exist_ok=True)

    with TemporaryDirectory(prefix="talos-norm-", dir=work_dir) as tmp_str:
        tmp = Path(tmp_str)
        src = tmp / "input.stl"
        dst = tmp / "output.stl"
        src.write_bytes(raw)
        fmt, _ = sniff_stl(src)

        if fmt == "ascii":
            if not body.convert_ascii:
                raise HTTPException(400, "File is an ASCII STL; enable convert_ascii to convert it.")
            info = ascii_to_binary(src, dst, scale=scale)
            norm = {
                "from": f"ascii({body.units})",
                "to": "binary(mm)",
                "units": body.units,
                "scale": scale,
                "triangles": info["triangle_count"],
            }
        elif fmt == "binary":
            if scale == 1.0:
                raise HTTPException(400, "Model is already a binary STL in millimeters.")
            info = scale_binary_stl(src, dst, scale=scale)
            norm = {
                "from": f"binary({body.units})",
                "to": "binary(mm)",
                "units": body.units,
                "scale": scale,
                "triangles": info["triangle_count"],
            }
        else:
            raise HTTPException(422, "File is not a valid ASCII or binary STL.")

        base_msg = (body.message or f"Normalize {body.path} ({norm['from']} -> {norm['to']})").strip()
        trailer = f"Talos-Normalized: {body.path} ({norm['from']} -> {norm['to']}, scale={scale})"
        result = commit_changes(
            repository,
            CommitPlan(
                branch=branch,
                parent=body.parent,
                actor=user.username,
                message=f"{base_msg}\n\n{trailer}",
                files_to_write={body.path: dst},
                allow_replace=True,
                require_all_staged=False,
                work_dir=work_dir,
            ),
        )

    return {
        "snapshot_id": result.snapshot_id,
        "branch": result.branch,
        "path": body.path,
        "normalized": norm,
    }


@router.post("/export-stl", status_code=201)
def export_step_to_stl(
    repo: str,
    body: ExportStlRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    if not is_step_path(body.path):
        raise HTTPException(400, "Only .step/.stp/.iges/.igs files can be exported to STL.")
    if not body.parent:
        raise HTTPException(400, "A parent snapshot is required to export an existing CAD file.")

    try:
        cache_dir, manifest = ensure_step_cache(
            repository, body.parent, body.path, quality=body.quality
        )
    except (FileNotFoundError, RuntimeError, ValueError, OSError) as exc:
        raise HTTPException(422, str(exc)) from exc

    out_path = (
        body.output_path.strip().lstrip("/")
        if body.output_path and body.output_path.strip()
        else str(PurePosixPath(body.path).with_suffix(".stl"))
    )
    work_dir = request.app.state.projects.settings.effective_work_dir
    base_msg = (body.message or f"Export {body.path} -> {out_path} ({body.quality})").strip()
    result = commit_changes(
        repository,
        CommitPlan(
            branch=branch,
            parent=body.parent,
            actor=user.username,
            author=user.commit_author,
            message=base_msg,
            files_to_write={out_path: cache_dir / "combined.stl"},
            allow_replace=True,
            require_all_staged=False,
            work_dir=work_dir,
        ),
    )
    return {
        "snapshot_id": result.snapshot_id,
        "branch": result.branch,
        "path": out_path,
        "triangle_count": manifest["triangle_count"],
        "parts": manifest.get("parts", []),
    }


@router.get("/case-summary")
def openfoam_case_summary(
    repo: str,
    repository: Repository,
    path: str = "",
    rev: str = "HEAD",
) -> dict[str, Any]:
    try:
        snapshot = repository.get_snapshot(rev)["id"]
        entries = repository.snapshot_tree(snapshot)["entries"]
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc

    prefix = path.strip("/")
    def _join(rel: str) -> str:
        return f"{prefix}/{rel}" if prefix else rel

    entry_paths = {e["path"] for e in entries}
    control_path = _join("system/controlDict")
    if control_path not in entry_paths:
        raise HTTPException(404, f"No OpenFOAM case (missing {control_path}) at {rev}.")

    ctrl_text = repository.read_snapshot_file(snapshot, control_path).decode("utf-8", errors="replace")
    ctrl = parse_control_dict(ctrl_text)

    u_path = _join("0/U") if _join("0/U") in entry_paths else (
        _join("0.orig/U") if _join("0.orig/U") in entry_paths else None
    )
    patches = (
        parse_u_patches(repository.read_snapshot_file(snapshot, u_path).decode("utf-8", errors="replace"))
        if u_path
        else []
    )

    dicts = {
        name: _join(f"system/{name}") in entry_paths
        for name in (
            "blockMeshDict",
            "surfaceFeatureExtractDict",
            "snappyHexMeshDict",
            "decomposeParDict",
            "fvSchemes",
            "fvSolution",
        )
    }
    has_allrun = _join("Allrun") in entry_paths
    has_zero_orig = any(p.startswith(_join("0.orig/")) for p in entry_paths)
    has_zero = any(p.startswith(_join("0/")) for p in entry_paths)

    steps: list[str] = []
    if has_allrun:
        steps.append("bash ./Allrun")
    else:
        if has_zero_orig and not has_zero:
            steps.append("cp -r 0.orig 0")
        if dicts["blockMeshDict"]:
            steps.append("blockMesh")
        if dicts["surfaceFeatureExtractDict"]:
            steps.append("surfaceFeatureExtract")
        if dicts["snappyHexMeshDict"]:
            steps.append("snappyHexMesh -overwrite")
        steps.append("checkMesh")
        try:
            solver = validate_solver_name(ctrl.get("application"))
            steps.append(solver)
        except ValueError:
            pass

    return {
        "rev": snapshot,
        "path": prefix,
        "solver": ctrl.get("application"),
        "end_time": ctrl.get("end_time"),
        "delta_t": ctrl.get("delta_t"),
        "function_objects": ctrl.get("function_objects", []),
        "patches": patches,
        "dicts": dicts,
        "has_allrun": has_allrun,
        "steps": steps,
    }
