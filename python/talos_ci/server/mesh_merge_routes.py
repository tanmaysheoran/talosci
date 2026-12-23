"""HTTP routes for inspecting, previewing, approving, regenerating, and uploading mesh merges."""

from __future__ import annotations

import io
import tempfile
import zipfile
from importlib import import_module
from pathlib import Path, PurePosixPath
from typing import Annotated, Any

from fastapi import APIRouter, File, Form, HTTPException, Query, Request, UploadFile
from pydantic import BaseModel, Field

from talos_ci._native import StorageDurabilityError
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.mesh_merges import (
    check_merge_version,
    enrich_merge_payload,
    merge_for_write,
    merge_root,
    read_merge_state,
    validate_freshness,
    write_merge_state,
)
from talos_ci.server.projects import Repository
from talos_ci.server.workspaces import branch_name, protect_branch, repo_lock
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/repos/{repo}", tags=["mesh-merges"])

MAX_UPLOAD_ARCHIVE_BYTES = 50 * 1024 * 1024
MAX_UPLOAD_EXPANDED_BYTES = 100 * 1024 * 1024
MAX_UPLOAD_FILES = 64


class AcceptCandidateRequest(BaseModel):
    branch: str
    candidate_id: str = Field(min_length=8, max_length=128)
    operation_id: str | None = None
    expected_generation: int | None = None
    request_id: str | None = Field(default=None, max_length=128)


class RegenerateMeshRequest(BaseModel):
    branch: str
    group: str = Field(min_length=1, max_length=512)
    recipe: str | None = Field(default=None, max_length=128)
    operation_id: str | None = None
    expected_generation: int | None = None


def _open_pending_readonly(repository: TalosRepository, branch: str) -> tuple[dict[str, Any], TalosRepository]:
    location = merge_root(repository, branch_name(branch))
    state = read_merge_state(location)
    if state is None:
        raise HTTPException(404, "No merge is pending on this branch.")
    return state, TalosRepository.open(location / "worktree")


def _extract_safe_mesh_zip(raw: bytes, dest: Path) -> None:
    if len(raw) > MAX_UPLOAD_ARCHIVE_BYTES:
        raise HTTPException(413, "Uploaded mesh archive exceeds 50 MiB limit.")
    try:
        zf = zipfile.ZipFile(io.BytesIO(raw))
    except zipfile.BadZipFile as exc:
        raise HTTPException(422, "Upload must be a valid zip archive containing polyMesh files.") from exc
    with zf:
        infos = [i for i in zf.infolist() if not i.is_dir()]
        if not infos or len(infos) > MAX_UPLOAD_FILES:
            raise HTTPException(422, f"Archive must contain between 1 and {MAX_UPLOAD_FILES} files.")
        normalized: list[tuple[zipfile.ZipInfo, list[str]]] = []
        total_expanded = 0
        for info in infos:
            mode = (info.external_attr >> 16) & 0o170000
            if mode == 0o120000:
                raise HTTPException(422, "Symbolic links are forbidden in uploaded mesh archives.")
            name = info.filename
            if not name or name.startswith("/") or "\\" in name or "\0" in name:
                raise HTTPException(422, f"Unsafe archive path: {name!r}")
            parts = [p for p in PurePosixPath(name).parts if p not in ("", ".")]
            if not parts or any(p in ("..", ".talos") for p in parts):
                raise HTTPException(422, f"Unsafe archive path: {name!r}")
            total_expanded += info.file_size
            if total_expanded > MAX_UPLOAD_EXPANDED_BYTES:
                raise HTTPException(413, "Expanded mesh archive exceeds 100 MiB limit.")
            normalized.append((info, parts))
        first_dirs = {parts[0] for _, parts in normalized if len(parts) > 1}
        strip_prefix = len(first_dirs) == 1 and all(len(parts) > 1 for _, parts in normalized)
        seen: set[str] = set()
        for info, parts in normalized:
            rel_parts = parts[1:] if strip_prefix else parts
            rel = "/".join(rel_parts)
            if rel in seen:
                raise HTTPException(422, f"Duplicate archive entry: {rel}")
            seen.add(rel)
            target = (dest / rel).resolve()
            if not target.is_relative_to(dest.resolve()):
                raise HTTPException(422, f"Archive path escapes extraction root: {rel}")
            target.parent.mkdir(parents=True, exist_ok=True)
            data = zf.read(info)
            if len(data) > MAX_UPLOAD_EXPANDED_BYTES:
                raise HTTPException(413, "Expanded mesh file exceeds size limit.")
            target.write_bytes(data)


@router.get("/merge/regions")
def list_merge_regions(
    branch: str,
    group: str,
    repository: Repository,
    cursor: int = Query(default=0, ge=0),
    limit: int = Query(default=100, ge=1, le=500),
    operation_id: str | None = None,
) -> dict[str, Any]:
    """Return a paginated slice of regions for one pending mesh group (read-only)."""
    with repo_lock(repository):
        state, scratch = _open_pending_readonly(repository, branch)
        if operation_id is not None and state.get("operation_id") != operation_id:
            raise HTTPException(409, "Operation ID does not match active merge.")
        try:
            return scratch.mesh_merge_regions(group, cursor=cursor, limit=limit)
        except RuntimeError as exc:
            raise HTTPException(422, str(exc)) from exc


@router.get("/merge/preview")
def mesh_merge_preview(
    branch: str,
    group: str,
    repository: Repository,
    side: str = Query(default="result"),
    max_triangles: int = Query(default=20_000, ge=100, le=50_000),
    operation_id: str | None = None,
    expected_generation: int | None = None,
) -> dict[str, Any]:
    """Return bounded triangulated 3D preview data for base, ours, theirs, or result."""
    if side not in {"base", "ours", "theirs", "result"}:
        raise HTTPException(422, "Preview side must be base, ours, theirs, or result.")
    with repo_lock(repository):
        state, scratch = _open_pending_readonly(repository, branch)
        if operation_id is not None and state.get("operation_id") != operation_id:
            raise HTTPException(409, "Operation ID does not match active merge.")
        if expected_generation is not None:
            pending = scratch.pending_mesh_merge()
            if pending is None or pending["generation"] != expected_generation:
                raise HTTPException(409, "Stale preview generation. Refresh the review.")
        try:
            return scratch.mesh_merge_preview(group, side=side, max_triangles=max_triangles)
        except RuntimeError as exc:
            raise HTTPException(422, str(exc)) from exc


@router.post("/merge/accept")
def accept_mesh_candidate(
    repo: str,
    body: AcceptCandidateRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    """Authorize and record explicit approval of one immutable validated mesh candidate."""
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    with repo_lock(repository):
        location, state = merge_for_write(repository, branch, user.username, role)
        check_merge_version(state, body.operation_id)
        validate_freshness(repository, state)
        scratch = TalosRepository.open(location / "worktree")
        try:
            updated = scratch.accept_mesh_candidate(
                body.candidate_id,
                expected_generation=body.expected_generation,
                actor=user.username,
                request_id=body.request_id,
            )
        except StorageDurabilityError:
            raise
        except RuntimeError as exc:
            status = 409 if "stale" in str(exc).lower() else 422
            raise HTTPException(status, str(exc)) from exc
        state["generation"] = updated["generation"]
        state["operation_id"] = updated["operation_id"]
        write_merge_state(location, state)
        return enrich_merge_payload(request, repo, user, scratch, state)


@router.post("/merge/regenerate")
def regenerate_mesh_group(
    repo: str,
    body: RegenerateMeshRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    """Run optional mesh-only regeneration for an approved profile, or return offline guidance."""
    role = require_repo_role(request, user, repo, "write")
    branch = branch_name(body.branch)
    protect_branch(branch, role)
    with repo_lock(repository):
        location, state = merge_for_write(repository, branch, user.username, role)
        check_merge_version(state, body.operation_id)
        validate_freshness(repository, state)
        scratch = TalosRepository.open(location / "worktree")
        pending = scratch.pending_mesh_merge()
        if pending is None:
            raise HTTPException(409, "No pending mesh operation exists on this branch.")
        if body.expected_generation is not None and pending["generation"] != body.expected_generation:
            raise HTTPException(409, "Stale operation generation; refresh before regenerating.")
        group_entry = next((g for g in pending["groups"] if g["path"] == body.group), None)
        if group_entry is None:
            raise HTTPException(422, f"Unknown pending mesh group '{body.group}'.")
        expected_recipe = group_entry.get("recipe_profile")
        chosen_recipe = body.recipe or expected_recipe or "default"
        if expected_recipe and body.recipe and body.recipe != expected_recipe:
            raise HTTPException(422, f"Recipe '{body.recipe}' does not match '{expected_recipe}'.")
        try:
            plugin = import_module("talos_openfoam.mesh_regen")
        except ModuleNotFoundError:
            return {
                "status": "plugin_unavailable",
                "group": body.group,
                "recipe": chosen_recipe,
                "generation": pending["generation"],
                "guidance": (
                    "Optional OpenFOAM plugin is not installed on this server. "
                    "Export inputs locally, regenerate offline, and upload the validated mesh archive."
                ),
            }
        with tempfile.TemporaryDirectory(prefix="talos-hosted-regen-") as tmp_root:
            export_dir = Path(tmp_root) / "inputs"
            exported = scratch.export_mesh_inputs(body.group, export_dir)
            try:
                result = plugin.regenerate_polymesh(
                    export_dir=export_dir,
                    group_key=body.group,
                    recipe=chosen_recipe,
                    manifest_path=Path(exported["manifest_path"]),
                )
                updated = scratch.adopt_mesh_result(
                    body.group,
                    from_dir=Path(result["mesh_dir"]),
                    expected_generation=pending["generation"],
                    actor=user.username,
                )
            except StorageDurabilityError:
                raise
            except (RuntimeError, ValueError, OSError) as exc:
                raise HTTPException(422, str(exc)) from exc
        state["generation"] = updated["generation"]
        write_merge_state(location, state)
        payload = enrich_merge_payload(request, repo, user, scratch, state)
        payload["regeneration"] = {"recipe": chosen_recipe, "check_mesh": result.get("check_mesh")}
        return payload


@router.post("/merge/upload")
async def upload_replacement_mesh(
    repo: str,
    repository: Repository,
    request: Request,
    user: CurrentUser,
    branch: Annotated[str, Form()],
    group: Annotated[str, Form()],
    archive: Annotated[UploadFile, File()],
    operation_id: Annotated[str | None, Form()] = None,
    expected_generation: Annotated[int | None, Form()] = None,
) -> dict[str, Any]:
    """Validate and adopt a safely extracted uploaded polyMesh zip archive."""
    role = require_repo_role(request, user, repo, "write")
    clean_branch = branch_name(branch)
    protect_branch(clean_branch, role)
    raw = await archive.read(MAX_UPLOAD_ARCHIVE_BYTES + 1)
    with repo_lock(repository):
        location, state = merge_for_write(repository, clean_branch, user.username, role)
        check_merge_version(state, operation_id)
        validate_freshness(repository, state)
        scratch = TalosRepository.open(location / "worktree")
        with tempfile.TemporaryDirectory(prefix="talos-mesh-upload-") as tmp_root:
            extract_dir = Path(tmp_root) / "mesh"
            extract_dir.mkdir()
            _extract_safe_mesh_zip(raw, extract_dir)
            try:
                updated = scratch.adopt_mesh_result(
                    group,
                    from_dir=extract_dir,
                    expected_generation=expected_generation,
                    actor=user.username,
                )
            except StorageDurabilityError:
                raise
            except RuntimeError as exc:
                status = 409 if "stale" in str(exc).lower() else 422
                raise HTTPException(status, str(exc)) from exc
        state["generation"] = updated["generation"]
        write_merge_state(location, state)
        return enrich_merge_payload(request, repo, user, scratch, state)
