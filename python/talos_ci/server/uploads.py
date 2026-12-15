"""Multipart file, folder, and archive uploads with safe zip extraction and STL normalization."""

from __future__ import annotations

import stat
import zipfile
from pathlib import Path, PurePosixPath
from tempfile import TemporaryDirectory
from typing import Any

from fastapi import APIRouter, HTTPException, Request, UploadFile
from fastapi.responses import JSONResponse
from starlette.concurrency import run_in_threadpool

from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.commits import CommitPlan, PathConflictError, commit_changes
from talos_ci.server.projects import Repository
from talos_ci.server.settings import ServerSettings
from talos_ci.server.workspaces import branch_name, protect_branch, safe_path
from talos_ci.stl_tools import (
    UNIT_TO_MM,
    ascii_to_binary,
    scale_binary_stl,
    sniff_stl,
)

router = APIRouter(prefix="/api/repos/{repo}", tags=["uploads"])

JUNK_BASENAMES = {".ds_store", "thumbs.db", "desktop.ini"}
STREAM_CHUNK_BYTES = 1024 * 1024
MAX_ZIP_RATIO = 100.0
MIN_RATIO_CHECK_BYTES = 1024 * 1024


def _is_junk_path(rel_path: str) -> bool:
    parts = [p for p in rel_path.split("/") if p]
    if not parts:
        return True
    if any(p == "__MACOSX" for p in parts):
        return True
    return parts[-1].lower() in JUNK_BASENAMES or parts[-1].startswith("._")


def _clean_rel_path(raw: str, target_dir: str) -> str:
    raw = raw.strip().lstrip("/")
    if not raw or "\\" in raw or "\0" in raw:
        raise HTTPException(400, f"Invalid upload path: {raw!r}")
    parts = [p for p in raw.split("/") if p]
    if any(p in {".", "..", ".talos"} for p in parts):
        raise HTTPException(400, f"Unsafe upload path: {raw!r}")
    if target_dir:
        td_parts = [p for p in target_dir.strip("/").split("/") if p]
        if any(p in {".", "..", ".talos"} for p in td_parts):
            raise HTTPException(400, f"Invalid target directory: {target_dir!r}")
        parts = td_parts + parts
    return "/".join(parts)


def _parse_bool(value: Any, default: bool = False) -> bool:
    if value is None:
        return default
    if isinstance(value, bool):
        return value
    s = str(value).strip().lower()
    if s in {"1", "true", "yes", "on"}:
        return True
    if s in {"0", "false", "no", "off", ""}:
        return False
    return default


def _extract_safe_zip(
    zip_path: Path,
    dest_root: Path,
    target_dir: str,
    settings: ServerSettings,
    existing_count: int,
    existing_bytes: int,
) -> tuple[dict[str, Path], int, int]:
    """Safely extract a zip archive into `dest_root`, rejecting escapes, symlinks, encrypted entries, and zip bombs."""
    extracted: dict[str, Path] = {}
    file_count = existing_count
    total_bytes = existing_bytes

    try:
        zf = zipfile.ZipFile(zip_path, "r")
    except zipfile.BadZipFile as exc:
        raise HTTPException(400, f"Invalid zip archive: {exc}") from exc

    with zf:
        for info in zf.infolist():
            name = info.filename
            if name.endswith("/"):
                continue
            if _is_junk_path(name):
                continue

            # Reject encrypted entries
            if info.flag_bits & 0x1:
                raise HTTPException(400, f"Encrypted zip entry is not supported: {name}")

            # Reject symlinks
            mode = (info.external_attr >> 16) & 0xFFFF
            if stat.S_ISLNK(mode):
                raise HTTPException(400, f"Symlink entry is not allowed in zip archive: {name}")

            # Reject path traversal / backslashes / absolute paths
            if "\\" in name or name.startswith("/") or "\0" in name:
                raise HTTPException(400, f"Unsafe path in zip archive: {name}")
            parts = [p for p in name.split("/") if p]
            if not parts or any(p in {".", "..", ".talos"} for p in parts):
                raise HTTPException(400, f"Unsafe path in zip archive: {name}")

            file_count += 1
            if file_count > settings.max_upload_files:
                raise HTTPException(
                    413, f"Upload exceeds maximum file limit ({settings.max_upload_files})."
                )

            # Zip bomb check (declared size + compression ratio)
            if info.file_size > settings.max_expanded_bytes:
                raise HTTPException(413, "Zip archive exceeds expanded size limit.")
            if info.file_size >= MIN_RATIO_CHECK_BYTES:
                comp = max(1, info.compress_size)
                if info.file_size / comp > MAX_ZIP_RATIO:
                    raise HTTPException(413, f"Zip archive compression ratio too high for {name}.")

            rel = _clean_rel_path("/".join(parts), target_dir)
            out_path = safe_path(dest_root, rel)
            out_path.parent.mkdir(parents=True, exist_ok=True)

            entry_bytes = 0
            with zf.open(info, "r") as src_fh, out_path.open("wb") as dst_fh:
                while True:
                    chunk = src_fh.read(STREAM_CHUNK_BYTES)
                    if not chunk:
                        break
                    entry_bytes += len(chunk)
                    total_bytes += len(chunk)
                    if total_bytes > settings.max_expanded_bytes:
                        raise HTTPException(
                            413,
                            f"Expanded upload exceeds limit ({settings.max_expanded_bytes} bytes).",
                        )
                    if entry_bytes >= MIN_RATIO_CHECK_BYTES:
                        comp = max(1, info.compress_size)
                        if entry_bytes / comp > MAX_ZIP_RATIO:
                            raise HTTPException(
                                413, f"Zip archive compression ratio too high for {name}."
                            )
                    dst_fh.write(chunk)

            extracted[rel] = out_path

    return extracted, file_count, total_bytes


def _maybe_normalize_stl(
    rel_path: str,
    src_path: Path,
    norm_dir: Path,
    *,
    stl_ascii: str,
    stl_units: str,
) -> tuple[Path, dict[str, Any] | None]:
    if PurePosixPath(rel_path).suffix.lower() != ".stl":
        return src_path, None

    scale = UNIT_TO_MM[stl_units]
    fmt, _ = sniff_stl(src_path)
    if fmt == "invalid":
        return src_path, None

    dest_path = norm_dir / rel_path
    if fmt == "ascii":
        if stl_ascii == "convert":
            info = ascii_to_binary(src_path, dest_path, scale=scale)
            return dest_path, {
                "from": "ascii",
                "to": "binary",
                "units": stl_units,
                "scale": scale,
                "triangles": info["triangle_count"],
            }
        return src_path, None

    # Binary STL
    if scale != 1.0:
        info = scale_binary_stl(src_path, dest_path, scale=scale)
        return dest_path, {
            "from": f"binary({stl_units})",
            "to": "binary(mm)",
            "units": stl_units,
            "scale": scale,
            "triangles": info["triangle_count"],
        }
    return src_path, None


@router.post("/uploads", status_code=201)
async def upload_files(
    repo: str,
    repository: Repository,
    request: Request,
    user: CurrentUser,
):
    role = require_repo_role(request, user, repo, "write")
    settings: ServerSettings = request.app.state.projects.settings
    work_dir = settings.effective_work_dir
    if work_dir is not None:
        work_dir.mkdir(parents=True, exist_ok=True)

    form = await request.form()
    raw_branch = form.get("branch")
    if not isinstance(raw_branch, str) or not raw_branch.strip():
        raise HTTPException(400, "A target branch is required.")
    branch = branch_name(raw_branch.strip())
    protect_branch(branch, role)

    raw_parent = form.get("parent")
    parent = raw_parent.strip() if isinstance(raw_parent, str) and raw_parent.strip() else None

    raw_message = form.get("message")
    message = raw_message.strip() if isinstance(raw_message, str) and raw_message.strip() else "Upload files"

    raw_target_dir = form.get("target_dir")
    target_dir = raw_target_dir.strip() if isinstance(raw_target_dir, str) else ""

    replace = _parse_bool(form.get("replace"), default=False)
    extract_zip = _parse_bool(form.get("extract_zip"), default=False)

    stl_ascii = str(form.get("stl_ascii") or "keep").strip().lower()
    if stl_ascii not in {"convert", "keep"}:
        raise HTTPException(400, "stl_ascii must be 'convert' or 'keep'.")

    stl_units = str(form.get("stl_units") or "mm").strip().lower()
    if stl_units not in UNIT_TO_MM:
        raise HTTPException(400, "stl_units must be one of mm, cm, m, in.")

    uploaded: list[UploadFile] = []
    for key in ("files[]", "files"):
        for item in form.getlist(key):
            if isinstance(item, UploadFile) or hasattr(item, "read"):
                uploaded.append(item)  # type: ignore[arg-type]

    if not uploaded:
        raise HTTPException(400, "Attach at least one file to upload.")

    raw_paths: list[str] = []
    for key in ("paths[]", "paths"):
        for item in form.getlist(key):
            if isinstance(item, str):
                raw_paths.append(item)

    if raw_paths and len(raw_paths) != len(uploaded):
        raise HTTPException(400, "paths[] length must match files[] length.")

    with TemporaryDirectory(prefix="talos-upload-", dir=work_dir) as tmp_root_str:
        tmp_root = Path(tmp_root_str)
        spool_dir = tmp_root / "spool"
        extract_dir = tmp_root / "extracted"
        norm_dir = tmp_root / "normalized"
        spool_dir.mkdir()
        extract_dir.mkdir()
        norm_dir.mkdir()

        total_upload_bytes = 0
        spooled_items: list[tuple[str, Path]] = []

        for idx, up in enumerate(uploaded):
            rel_hint = raw_paths[idx] if raw_paths else (up.filename or "")
            if not rel_hint:
                raise HTTPException(400, f"Uploaded file #{idx + 1} has no path or filename.")
            if _is_junk_path(rel_hint):
                await up.close()
                continue
            spooled_file = spool_dir / f"upload_{idx}"
            with spooled_file.open("wb") as fh:
                while True:
                    chunk = await up.read(STREAM_CHUNK_BYTES)
                    if not chunk:
                        break
                    total_upload_bytes += len(chunk)
                    if total_upload_bytes > settings.max_upload_bytes:
                        await up.close()
                        raise HTTPException(
                            413,
                            f"Upload exceeds maximum size ({settings.max_upload_bytes} bytes).",
                        )
                    fh.write(chunk)
            await up.close()
            spooled_items.append((rel_hint, spooled_file))

        if not spooled_items:
            raise HTTPException(400, "No valid files found to upload.")

        def process_and_commit() -> dict[str, Any]:
            files_to_write: dict[str, Path] = {}
            normalizations: dict[str, dict[str, Any]] = {}
            file_count = 0
            expanded_bytes = 0

            for rel_hint, spooled_path in spooled_items:
                is_zip = extract_zip and rel_hint.lower().endswith(".zip")
                if is_zip:
                    extracted, file_count, expanded_bytes = _extract_safe_zip(
                        spooled_path,
                        extract_dir,
                        target_dir,
                        settings,
                        file_count,
                        expanded_bytes,
                    )
                    for rel_path, disk_path in extracted.items():
                        final_path, norm = _maybe_normalize_stl(
                            rel_path,
                            disk_path,
                            norm_dir,
                            stl_ascii=stl_ascii,
                            stl_units=stl_units,
                        )
                        files_to_write[rel_path] = final_path
                        if norm:
                            normalizations[rel_path] = norm
                else:
                    file_count += 1
                    if file_count > settings.max_upload_files:
                        raise HTTPException(
                            413,
                            f"Upload exceeds maximum file limit ({settings.max_upload_files}).",
                        )
                    expanded_bytes += spooled_path.stat().st_size
                    if expanded_bytes > settings.max_expanded_bytes:
                        raise HTTPException(
                            413,
                            f"Upload exceeds expanded size limit ({settings.max_expanded_bytes} bytes).",
                        )
                    rel_path = _clean_rel_path(rel_hint, target_dir)
                    final_path, norm = _maybe_normalize_stl(
                        rel_path,
                        spooled_path,
                        norm_dir,
                        stl_ascii=stl_ascii,
                        stl_units=stl_units,
                    )
                    files_to_write[rel_path] = final_path
                    if norm:
                        normalizations[rel_path] = norm

            if not files_to_write:
                raise HTTPException(400, "Archive contained no uploadable files.")

            commit_msg = message
            if normalizations:
                trailers = []
                for path_key, info in sorted(normalizations.items()):
                    trailers.append(
                        f"Talos-Normalized: {path_key} ({info['from']} -> {info['to']}, scale={info['scale']})"
                    )
                commit_msg = commit_msg.rstrip() + "\n\n" + "\n".join(trailers)

            result = commit_changes(
                repository,
                CommitPlan(
                    branch=branch,
                    parent=parent,
                    actor=user.username,
                    author=user.commit_author,
                    message=commit_msg,
                    files_to_write=files_to_write,
                    allow_replace=replace,
                    require_all_staged=False,
                    work_dir=work_dir,
                ),
            )

            file_records = []
            for rel_path in sorted(files_to_write):
                rep = result.added_reports.get(rel_path)
                aid = (rep or {}).get("artifact_id") or result.tree_entries.get(rel_path)
                file_records.append(
                    {
                        "path": rel_path,
                        "artifact_id": aid,
                        "encoding": (rep or {}).get("encoding"),
                        "fallback_reason": (rep or {}).get("fallback_reason"),
                        "normalized": normalizations.get(rel_path),
                    }
                )

            return {
                "snapshot_id": result.snapshot_id,
                "branch": result.branch,
                "files": file_records,
            }

        try:
            payload = await run_in_threadpool(process_and_commit)
        except PathConflictError as exc:
            return JSONResponse(
                {
                    "detail": str(exc),
                    "conflicts": exc.conflicts,
                },
                status_code=409,
            )
        from talos_ci.server.pulls import on_branch_updated

        on_branch_updated(
            request,
            repo,
            repository,
            branch=payload["branch"],
            snapshot_id=payload["snapshot_id"],
            actor=user.username,
        )
        return payload
