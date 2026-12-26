"""Read immutable project files directly from the snapshot store."""

from pathlib import PurePosixPath

from fastapi import APIRouter, HTTPException, Response

from talos_ci.server.projects import Repository

router = APIRouter(prefix="/api/repos/{repo}", tags=["files"])

IMAGE_TYPES = {
    ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg",
    ".gif": "image/gif", ".webp": "image/webp", ".avif": "image/avif",
    ".svg": "image/svg+xml",
}
MODEL_KINDS = {".ply": "ply", ".obj": "obj", ".ugrid": "ugrid"}
BINARY_TYPES = {
    ".sldprt", ".sldasm", ".slddrw", ".sldblk", ".blend", ".fbx", ".glb",
    ".sim", ".ccm", ".cgns", ".cas", ".msh",
}


@router.get("/tree")
def tree(repository: Repository, rev: str = "HEAD", sizes: bool = False) -> dict:
    try:
        snapshot = repository.get_snapshot(rev)["id"]
    except RuntimeError as exc:
        status = repository.status()
        branch = status["branch"]
        if status["head_snapshot"] is None and (
            rev == "HEAD" or (branch and rev in {branch, f"refs/heads/{branch}"})
        ):
            return {"rev": None, "entries": []}
        raise HTTPException(404, str(exc)) from exc
    try:
        entries = repository.snapshot_tree(snapshot)["entries"]
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc
    if sizes:
        for entry in entries:
            entry["size_bytes"] = artifact_size(repository, entry["artifact_id"])
    return {"rev": snapshot, "entries": entries}


def artifact_size(repository: Repository, artifact_id: str) -> int | None:
    try:
        return repository.get_artifact(artifact_id)["size_bytes"]
    except RuntimeError:
        return None


def file_kind(path: str, data: bytes) -> str:
    ext = PurePosixPath(path).suffix.lower()
    if ext in IMAGE_TYPES:
        return "image"
    if ext == ".stl":
        return "stl"
    if ext == ".parquet":
        return "parquet"
    if ext in MODEL_KINDS and not (ext == ".obj" and b"\0" in data[:512]):
        return MODEL_KINDS[ext]
    if ext in BINARY_TYPES or path.lower().endswith((".cas.h5", ".msh.h5")):
        return "binary"
    if b"\0" not in data:
        try:
            data.decode("utf-8")
        except UnicodeDecodeError:
            pass
        else:
            if ext in {".yaml", ".yml"}:
                return "yaml"
            if ext in {".md", ".markdown"}:
                return "markdown"
            return "text"
    return "binary"


@router.get("/file")
def file(repository: Repository, path: str, rev: str = "HEAD") -> Response:
    try:
        snapshot = repository.get_snapshot(rev)["id"]
        data = repository.read_snapshot_file(snapshot, path)
    except RuntimeError as exc:
        raise HTTPException(404, str(exc)) from exc
    ext = PurePosixPath(path).suffix.lower()
    return Response(
        data,
        media_type="application/octet-stream",
        headers={
            "X-Talos-Kind": file_kind(path, data),
            "X-Talos-Revision": snapshot,
            "X-Talos-Media-Type": IMAGE_TYPES.get(ext, "application/octet-stream"),
            "X-Content-Type-Options": "nosniff",
            "Content-Disposition": "attachment",
        },
    )
