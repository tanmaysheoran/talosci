"""Authenticated, snapshot-pinned format inspection and engineering scenes."""

import json
import re
from io import BytesIO
from pathlib import PurePosixPath
from threading import BoundedSemaphore

from fastapi import APIRouter, HTTPException, Query, Response

from talos_ci import _native, blake3_hex
from talos_ci.formats import inspect_format
from talos_ci.server.format_companions import read_companion, validate_glb
from talos_ci.server.format_fusion import fusion_scene
from talos_ci.server.format_scene import MAX_JSON, SceneError, validate_scene
from talos_ci.server.projects import Repository

router = APIRouter(prefix="/api/repos/{repo}/formats", tags=["formats"])

MAX_INPUT = 64 << 20
HASH = re.compile(r"[0-9a-f]{64}")
NATIVE_SCENES = {
    ".blend": ("blend", "native/blender"),
    ".ma": ("ma", "native/maya-ascii"),
    ".cdb": ("cdb", "ansys/mapdl-cdb-archive"),
}
FLUENT_IDS = {
    ".cas.h5": "ansys/fluent-case-hdf5",
    ".msh.h5": "ansys/fluent-mesh-hdf5",
    ".dat.h5": "ansys/fluent-data-hdf5",
}
COMPANION_IDS = {
    ".sldprt": "native/solidworks-part",
    ".sldasm": "native/solidworks-assembly",
    ".slddrw": "native/solidworks-drawing",
    ".fcstd": "native/freecad",
    ".f3z": "native/fusion-archive",
    ".mb": "native/maya-binary",
    ".f3d": "native/fusion-design",
    **{suffix: format_id for suffix, (_, format_id) in NATIVE_SCENES.items()},
}
_scene_slots = BoundedSemaphore(2)


def _valid_path(path: str) -> bool:
    return (
        0 < len(path) <= 4096
        and not any(ord(char) < 32 or char in "\\:" for char in path)
        and all(part and part not in {".", ".."} and part.lower() != ".talos"
                for part in path.split("/"))
    )


class SnapshotFiles:
    def __init__(self, repository: Repository, rev: str):
        self.repository = repository
        try:
            resolved = repository.get_snapshot(rev)
            self.snapshot = resolved["id"]
            tree_id = resolved["snapshot"]["tree_id"]
            tree = repository.export_raw_blob("object", tree_id)
            if blake3_hex(tree) != tree_id:
                raise ValueError("Snapshot tree does not match its identity.")
            entries = json.loads(tree)["entries"]
        except _native.StorageDurabilityError:
            raise
        except (RuntimeError, ValueError, KeyError) as exc:
            raise HTTPException(404, "Snapshot unavailable.") from exc
        self.entries = {entry["path"]: entry for entry in entries}

    def artifact(self, path: str) -> dict:
        if not _valid_path(path):
            raise HTTPException(422, "Invalid snapshot path.")
        entry = self.entries.get(path)
        if entry is None:
            raise HTTPException(404, "File does not exist at this snapshot.")
        if entry["mode"] != "0644":
            raise HTTPException(422, "Only regular, non-executable snapshot files are supported.")
        try:
            artifact = self.repository.get_artifact(entry["artifact_id"])
        except _native.StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise HTTPException(422, "Snapshot file metadata is unavailable.") from exc
        if not HASH.fullmatch(artifact["content_hash"]) or artifact["size_bytes"] < 0:
            raise HTTPException(422, "Invalid snapshot file metadata.")
        return {**artifact, "artifact_id": entry["artifact_id"]}

    def read(self, artifact: dict, limit: int) -> bytes:
        size = artifact["size_bytes"]
        if size > limit:
            raise HTTPException(413, "Snapshot file exceeds the scene byte limit.")
        try:
            layout = self.repository.mesh_inspect(artifact["content_hash"])
            if (layout["size_bytes"], layout["content_hash"]) != (size, artifact["content_hash"]):
                raise SceneError("Snapshot layout size disagrees with the file metadata.")
            data = self.repository.read_artifact(artifact["artifact_id"])
        except _native.StorageDurabilityError:
            raise
        except RuntimeError as exc:
            raise SceneError("Snapshot content cannot be read or is not available locally.") from exc
        if len(data) != size or blake3_hex(data) != artifact["content_hash"]:
            raise SceneError("Snapshot file metadata disagrees with the stored bytes.")
        return data


def _render(files: SnapshotFiles, path: str, artifact: dict) -> tuple[str, dict]:
    suffix = next((suffix for suffix in FLUENT_IDS if path.lower().endswith(suffix)), None)
    if suffix:
        from talos_ci.server.format_fluent import fluent_scene

        data = files.read(artifact, MAX_INPUT)
        case = None
        if suffix == ".dat.h5":
            companion = read_companion(files, path, artifact, kind="case")
            if companion is None:
                raise SceneError("Fluent results require a source-bound .talos-case.json link.")
            case = companion
        return FLUENT_IDS[suffix], fluent_scene(data, suffix, case)

    suffix = PurePosixPath(path).suffix.lower()
    companion = (
        read_companion(files, path, artifact, kind="glb") if suffix in COMPANION_IDS else None
    )
    if companion is not None:
        target, data = companion
        validate_glb(data)
        return COMPANION_IDS[suffix], {
            "provenance": "snapshot-bound-glb",
            "units": "m",
            "objects": [],
            "warnings": [
                "Viewing a source-bound GLB export. Geometry and materials come from the export.",
            ],
            "glb_path": target,
        }
    if suffix == ".f3d":
        return COMPANION_IDS[suffix], fusion_scene(files.read(artifact, MAX_INPUT))
    if suffix not in NATIVE_SCENES:
        raise SceneError("No supported scene representation is available for this file.")
    provider = getattr(_native, "_design_scene", None)
    if provider is None:
        raise SceneError("This installation has no native design scene reader.")
    kind, format_id = NATIVE_SCENES[suffix]
    data = files.read(artifact, MAX_INPUT)
    try:
        raw = provider(kind, data)
        if len(raw.encode("utf-8")) > MAX_JSON:
            raise HTTPException(413, "Scene exceeds the JSON byte limit.")
        parsed = json.loads(raw)
    except _native.StorageDurabilityError:
        raise
    except (ValueError, RuntimeError) as exc:
        raise SceneError(str(exc)[:512]) from exc
    if not isinstance(parsed, dict) or {"image_png", "glb_path"} & parsed.keys():
        raise SceneError("Native reader returned an unsupported scene representation.")
    return format_id, parsed


@router.get("/inspect")
def inspect(
    repository: Repository, path: str, rev: str = Query(default="HEAD", max_length=4096),
) -> Response:
    files = SnapshotFiles(repository, rev)
    artifact = files.artifact(path)
    if not hasattr(repository._native, "inspect_format_json"):
        raise HTTPException(422, "Format inspection needs a newer TalosCI native module.")
    try:
        report = inspect_format(repository, path, files.snapshot)
    except _native.StorageDurabilityError:
        raise
    except (RuntimeError, ValueError) as exc:
        raise HTTPException(422, "Snapshot file could not be inspected.") from exc
    if not isinstance(report, dict) or report.get("schema") != "talos.inspection.v1":
        raise HTTPException(422, "Invalid inspection report.")
    if (report.get("snapshot"), report.get("path"), report.get("content_hash")) != (
        files.snapshot, path, artifact["content_hash"],
    ):
        raise HTTPException(422, "Inspection does not match the requested snapshot file.")
    return _json_response(report)


@router.get("/scene")
def scene(
    repository: Repository, path: str, rev: str = Query(default="HEAD", max_length=4096),
) -> Response:
    if not _scene_slots.acquire(blocking=False):
        raise HTTPException(503, "Scene readers are busy.", headers={"Retry-After": "5"})
    try:
        files = SnapshotFiles(repository, rev)
        artifact = files.artifact(path)
        format_id, payload = _render(files, path, artifact)
        validate_scene(payload)
        payload.update(
            schema="talos.scene.v1", snapshot=files.snapshot, path=path,
            content_hash=artifact["content_hash"], format_id=format_id,
        )
        return _json_response(payload)
    except SceneError as exc:
        raise HTTPException(422, str(exc)) from exc
    finally:
        _scene_slots.release()


def _json_response(payload: dict) -> Response:
    encoder = json.JSONEncoder(ensure_ascii=True, allow_nan=False, separators=(",", ":"))
    with BytesIO() as output:
        try:
            for part in encoder.iterencode(payload):
                encoded = part.encode("ascii")
                if output.tell() + len(encoded) > MAX_JSON:
                    raise HTTPException(413, "Format response exceeds the JSON byte limit.")
                output.write(encoded)
        except (TypeError, ValueError, RecursionError) as exc:
            raise HTTPException(422, "Invalid format response.") from exc
        return Response(output.getvalue(), media_type="application/json")
