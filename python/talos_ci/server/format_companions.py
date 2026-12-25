"""Validate snapshot-local scene and field associations."""

import json
import struct
from typing import TYPE_CHECKING

from fastapi import HTTPException

from talos_ci.server.format_scene import SceneError

if TYPE_CHECKING:
    from talos_ci.server.formats import SnapshotFiles

LINKS = {
    "glb": (".talos-preview.json", "talos.preview-link.v1", (".glb",), 32 << 20),
    "case": (".talos-case.json", "talos.case-link.v1", (".cas.h5", ".msh.h5"), 64 << 20),
}


def _unique_pairs(pairs: list[tuple[str, object]]) -> dict:
    result = dict(pairs)
    if len(result) != len(pairs):
        raise SceneError("Companion link has duplicate keys.")
    return result


def read_companion(
    files: "SnapshotFiles", path: str, artifact: dict, *, kind: str,
) -> tuple[str, bytes] | None:
    suffix, schema, expected_extensions, limit = LINKS[kind]
    marker = path + suffix
    if marker not in files.entries:
        return None
    try:
        raw = files.read(files.artifact(marker), 8 << 10)
        link = json.loads(raw, object_pairs_hook=_unique_pairs)
        path_key, hash_key = f"{kind}_path", f"{kind}_hash"
        if not isinstance(link, dict) or link.keys() != {"schema", "source_hash", path_key, hash_key}:
            raise SceneError("Invalid companion link fields.")
        if link["schema"] != schema or link["source_hash"] != artifact["content_hash"]:
            raise SceneError("Companion link does not match the source content hash.")
        target = link[path_key]
        if not isinstance(target, str) or not target.lower().endswith(expected_extensions):
            raise SceneError("Invalid companion file type.")
        target_artifact = files.artifact(target)
        if link[hash_key] != target_artifact["content_hash"]:
            raise SceneError("Companion file content hash does not match the link.")
        return target, files.read(target_artifact, limit)
    except HTTPException as exc:
        if exc.status_code == 413:
            raise
        raise SceneError("Companion link must reference a regular file in this snapshot.") from exc
    except (UnicodeDecodeError, json.JSONDecodeError, RecursionError) as exc:
        raise SceneError("Invalid companion link JSON.") from exc


def _invalid_constant(value: str) -> None:
    raise SceneError(f"Invalid numeric literal in GLB: {value}.")


def validate_glb(data: bytes) -> None:
    if len(data) < 20 or struct.unpack_from("<4sII", data) != (b"glTF", 2, len(data)):
        raise SceneError("Companion is not a valid GLB v2 container.")
    json_len, json_type = struct.unpack_from("<I4s", data, 12)
    end = 20 + json_len
    if not 0 < json_len <= (2 << 20) or json_len % 4 or end > len(data) or json_type != b"JSON":
        raise SceneError("Invalid GLB JSON chunk.")
    try:
        model = json.loads(data[20:end].decode("utf-8"), object_pairs_hook=_unique_pairs,
                           parse_constant=_invalid_constant)
        if not isinstance(model, dict) or model.get("asset", {}).get("version") != "2.0":
            raise SceneError("Invalid GLB asset declaration.")
        for key in ("buffers", "images"):
            members = model.get(key, [])
            if not isinstance(members, list) or any(
                not isinstance(member, dict) or "uri" in member for member in members
            ):
                raise SceneError("GLB companions must embed their buffers and textures.")
    except (UnicodeError, json.JSONDecodeError, AttributeError, RecursionError) as exc:
        raise SceneError("Invalid GLB JSON chunk.") from exc
    buffers = model.get("buffers", [])
    if not isinstance(model.get("scenes"), list) or not model["scenes"]:
        raise SceneError("GLB companion has no scene.")
    if end != len(data):
        if end + 8 > len(data):
            raise SceneError("Truncated GLB binary chunk.")
        bin_len, bin_type = struct.unpack_from("<I4s", data, end)
        if bin_type != b"BIN\0" or bin_len % 4 or end + 8 + bin_len != len(data):
            raise SceneError("Invalid GLB binary chunk.")
        size = buffers[0].get("byteLength") if len(buffers) == 1 else None
        if type(size) is not int or not 0 <= bin_len - size <= 3 or size <= 0:
            raise SceneError("GLB buffer declaration does not match its binary chunk.")
    elif buffers:
        raise SceneError("GLB companion is missing its binary chunk.")
