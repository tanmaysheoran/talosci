import base64
import io
import json
import re
import zipfile
from pathlib import PurePosixPath

from fastapi import HTTPException

from talos_ci import _native
from talos_ci.cad_tools import cad_capabilities
from talos_ci.server.format_freecad import freecad_scene
from talos_ci.server.format_fusion import fusion_scene, validate_png
from talos_ci.server.format_scene import (
    MAX_JSON,
    MAX_OBJECTS,
    MAX_TRIANGLES,
    MAX_VERTICES,
    SceneError,
)

MAX_ASSEMBLY_PARTS = 64
DEFAULT_SW_COLOR = (0.75, 0.78, 0.82)
DEFAULT_STEP_COLOR = (204.0 / 255.0, 204.0 / 255.0, 204.0 / 255.0)
_BLEND_BACKUP = re.compile(r"\.blend\d+")
_SW_PREVIEW_WARNING = "Image only. No supported interactive 3D geometry is available."
_PREVIEW_META = {
    "f3z": (
        "fusion-embedded-thumbnail",
        "Image only. Fusion archive contains no supported 3D geometry.",
        "Fusion archive",
    ),
    "sldasm": ("solidworks-embedded-preview", _SW_PREVIEW_WARNING, "SOLIDWORKS assembly"),
    "sldprt": ("solidworks-embedded-preview", _SW_PREVIEW_WARNING, "SOLIDWORKS part"),
    "slddrw": ("solidworks-embedded-preview", _SW_PREVIEW_WARNING, "SOLIDWORKS drawing"),
}


def normalize_suffix(path: str) -> str:
    """Normalize a snapshot path suffix, mapping Blender backup extensions to `.blend`."""
    suffix = PurePosixPath(path).suffix.lower()
    return ".blend" if _BLEND_BACKUP.fullmatch(suffix) else suffix


def render_native_scene(
    files, path: str, artifact: dict, kind: str, max_input: int, max_json: int = MAX_JSON,
) -> dict:
    """Decode a native design scene or its bounded fallback representation."""
    provider = getattr(_native, "_design_scene", None)
    if provider is None:
        raise SceneError("This installation has no native design scene reader.")
    data = files.read(artifact, max_input)
    try:
        raw = provider(kind, data)
    except _native.StorageDurabilityError:
        raise
    except (ValueError, RuntimeError) as exc:
        message = str(exc)
        if not message.startswith("no_3d_geometry:"):
            raise SceneError(message[:512]) from exc
        if kind != "fcstd" or not message.startswith("no_3d_geometry: FreeCAD analytic BRep"):
            return _fallback_no_3d(files, path, data, kind, max_input, message)
        raw = freecad_scene(data)
    if len(raw.encode("utf-8")) > max_json:
        raise HTTPException(413, "Scene exceeds the JSON byte limit.")
    try:
        parsed = json.loads(raw)
    except ValueError as exc:
        raise SceneError("Native reader returned invalid scene JSON.") from exc
    if not isinstance(parsed, dict) or {"image_png", "glb_path"} & parsed.keys():
        raise SceneError("Native reader returned an unsupported scene representation.")
    return parsed


def _has_zstd_zip_member(data: bytes) -> bool:
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            return any(member.compress_type == 93 for member in archive.infolist())
    except (zipfile.BadZipFile, OSError, ValueError, EOFError):
        return False


def _fallback_no_3d(files, path: str, data: bytes, kind: str, max_input: int, message: str) -> dict:
    if kind == "f3d":
        try:
            return fusion_scene(data)
        except SceneError:
            if not _has_zstd_zip_member(data):
                raise
            return _rust_preview_scene(
                "f3d", data, "fusion-embedded-thumbnail",
                "Image only. Fusion geometry, component names and hierarchy are unavailable.",
                "Fusion document",
            )
    if kind == "sldasm":
        assembled = _solidworks_assembly_scene(files, path, data, max_input)
        if assembled is not None:
            return assembled
    preview_meta = _PREVIEW_META.get(kind)
    if preview_meta is not None:
        return _rust_preview_scene(kind, data, *preview_meta)
    raise SceneError(message[:512])


def _rust_preview_scene(kind: str, data: bytes, provenance: str, warning: str, name: str) -> dict:
    preview_provider = getattr(_native, "_design_preview_png", None)
    if preview_provider is None:
        raise SceneError("No embedded preview image is available.")
    try:
        raw_png = preview_provider(kind, data)
    except _native.StorageDurabilityError:
        raise
    except (ValueError, RuntimeError) as exc:
        raise SceneError(str(exc)[:512]) from exc
    png_bytes, width, height = validate_png(bytes(raw_png))
    return {
        "provenance": provenance, "units": None, "warnings": [warning],
        "image_png": base64.b64encode(png_bytes).decode("ascii"),
        "objects": [{
            "id": f"{kind}-preview", "name": name, "first_triangle": 0, "triangle_count": 0,
            "properties": {
                "Preview width": width, "Preview height": height, "Representation": "Image only",
            },
        }],
    }


def _resolve_assembly_parts(files, path: str, refs: list) -> list[str]:
    by_casefold: dict[str, str | None] = {}
    by_base: dict[str, str | None] = {}
    for entry_path, entry in files.entries.items():
        if entry.get("mode") != "0644":
            continue
        folded = entry_path.casefold()
        by_casefold[folded] = None if folded in by_casefold else entry_path
        base = PurePosixPath(entry_path).name.casefold()
        if base.endswith(".sldprt"):
            by_base[base] = None if base in by_base else entry_path
    parent = PurePosixPath(path).parent
    prefix = "" if str(parent) == "." else f"{parent}/"
    resolved: list[str] = []
    seen: set[str] = set()
    for raw in refs[:MAX_ASSEMBLY_PARTS]:
        if not isinstance(raw, str):
            continue
        normalized = raw.replace("\\", "/")
        if (
            not normalized or ":" in normalized or normalized.startswith("/")
            or any(ord(char) < 32 for char in normalized)
        ):
            continue
        parts = [seg for seg in normalized.split("/") if seg and seg != "."]
        if not parts or ".." in parts or not parts[-1].lower().endswith(".sldprt"):
            continue
        sibling = prefix + "/".join(parts)
        exact = files.entries.get(sibling)
        if exact is not None and exact.get("mode") == "0644":
            candidate = sibling
        else:
            candidate = by_casefold.get(sibling.casefold()) or by_base.get(parts[-1].casefold())
        if candidate is not None and candidate not in seen:
            seen.add(candidate)
            resolved.append(candidate)
    return resolved


def _solidworks_assembly_scene(files, path: str, data: bytes, max_input: int) -> dict | None:
    ref_provider = getattr(_native, "_solidworks_assembly_refs", None)
    scene_provider = getattr(_native, "_design_scene", None)
    if ref_provider is None or scene_provider is None:
        return None
    try:
        refs = json.loads(ref_provider(data))
    except _native.StorageDurabilityError:
        raise
    except (ValueError, RuntimeError):
        return None
    if not isinstance(refs, list) or not refs:
        return None
    part_paths = _resolve_assembly_parts(files, path, refs)
    decoded_parts: list[tuple[str, dict]] = []
    total_bytes, total_json = len(data), 0
    for part_path in part_paths:
        remaining = max_input - total_bytes
        if remaining <= 0:
            break
        part_artifact = files.artifact(part_path)
        if part_artifact["size_bytes"] > remaining:
            break
        part_bytes = files.read(part_artifact, remaining)
        total_bytes += len(part_bytes)
        try:
            raw = scene_provider("sldprt", part_bytes)
            total_json += len(raw.encode("utf-8"))
            if total_json > MAX_JSON:
                raise HTTPException(413, "SOLIDWORKS assembly exceeds the scene JSON byte limit.")
            parsed = json.loads(raw)
        except _native.StorageDurabilityError:
            raise
        except (ValueError, RuntimeError):
            continue
        if isinstance(parsed, dict) and isinstance(parsed.get("geometry"), dict):
            decoded_parts.append((part_path, parsed))
    return _merge_solidworks_parts(decoded_parts)


def _merge_solidworks_parts(decoded_parts: list[tuple[str, dict]]) -> dict | None:
    has_colors = any(isinstance(p["geometry"].get("vertex_colors"), list) for _, p in decoded_parts)
    positions: list[float] = []
    indices: list[int] = []
    colors: list[float] = []
    objects: list[dict] = []
    seen_ids: set[str] = set()
    for idx, (part_path, part) in enumerate(decoded_parts):
        geom = part["geometry"]
        pos, ind, part_objs = geom.get("positions"), geom.get("indices"), part.get("objects")
        if (
            not isinstance(pos, list) or not isinstance(ind, list)
            or not pos or not ind or len(pos) % 3 or len(ind) % 3
            or not isinstance(part_objs, list)
        ):
            continue
        vcount, tcount = len(pos) // 3, len(ind) // 3
        if not all(type(i) is int and 0 <= i < vcount for i in ind):
            continue
        base_v, tri_offset = len(positions) // 3, len(indices) // 3
        if (
            base_v + vcount > MAX_VERTICES
            or tri_offset + tcount > MAX_TRIANGLES
            or len(objects) + len(part_objs) > MAX_OBJECTS
        ):
            raise SceneError("SOLIDWORKS assembly exceeds scene geometry bounds.")
        positions.extend(pos)
        indices.extend(base_v + i for i in ind)
        if has_colors:
            pcolors = geom.get("vertex_colors")
            colors.extend(
                pcolors if isinstance(pcolors, list) and len(pcolors) == len(pos)
                else DEFAULT_SW_COLOR * vcount
            )
        stem = PurePosixPath(part_path).stem or f"part-{idx}"
        for obj_idx, obj in enumerate(part_objs):
            if not isinstance(obj, dict):
                continue
            start, count = obj.get("first_triangle", 0), obj.get("triangle_count", 0)
            if type(start) is not int or type(count) is not int:
                continue
            obj_id = f"{idx}:{obj_idx}:{obj.get('id') or ''}"[:512].rstrip(":")
            if obj_id in seen_ids:
                obj_id = f"{idx}:{obj_idx}"[:512]
            seen_ids.add(obj_id)
            props = obj.get("properties") if isinstance(obj.get("properties"), dict) else {}
            merged_obj = {
                "id": obj_id, "name": f"{stem}: {obj.get('name') or stem}"[:512],
                "first_triangle": tri_offset + start, "triangle_count": count, "properties": props,
            }
            if isinstance(obj.get("material"), str) and 0 < len(obj["material"]) <= 512:
                merged_obj["material"] = obj["material"]
            objects.append(merged_obj)
    if not indices:
        return None
    geometry: dict = {"positions": positions, "indices": indices}
    if has_colors:
        geometry["vertex_colors"] = colors
    return {
        "provenance": "solidworks-assembly-snapshot-parts", "units": "m", "up_axis": "y",
        "warnings": ["Referenced snapshot parts are shown with identity assembly placement."],
        "geometry": geometry, "objects": objects,
    }


def render_step_scene(files, path: str, artifact: dict, max_input: int) -> dict:
    """Tessellate a STEP Part 21 (`.p21`) file into a bounded `talos.scene.v1` payload."""
    cap = cad_capabilities()
    if not cap["step_enabled"]:
        raise SceneError(
            "STEP Part 21 3D previews require the optional 'cad' component "
            "(pip install 'talosci[cad]')."
        )
    data = files.read(artifact, max_input)
    import cascadio
    import numpy as np

    from talos_ci.cad_preview import load_cad_glb, source_parts

    try:
        glb_bytes = cascadio.load(
            data, file_type="step", tol_linear=0.25, tol_angular=0.25,
            merge_primitives=True, use_parallel=True,
        )
        if not glb_bytes:
            raise SceneError("OpenCASCADE returned empty geometry for STEP Part 21 file.")
        extracted_parts = source_parts(load_cad_glb(glb_bytes), PurePosixPath(path).stem or "body")
    except SceneError:
        raise
    except (ValueError, RuntimeError, TypeError, KeyError, OSError) as exc:
        raise SceneError(str(exc)[:512]) from exc
    has_colors = any(
        len(colors) == len(mesh.faces) > 0 and colors.ndim == 2 and colors.shape[1] >= 3
        and (colors[:, 0] >= 0).any()
        for _, mesh, colors in extracted_parts
    )
    positions, indices, vertex_colors, objects = [], [], [], []
    fallback_rgb = np.asarray(DEFAULT_STEP_COLOR, dtype=np.float64)
    for idx, (label, mesh, colors) in enumerate(extracted_parts):
        verts = np.asarray(mesh.vertices, dtype=np.float64) * 1000.0
        faces = np.asarray(mesh.faces, dtype=np.int64)
        if len(faces) == 0:
            continue
        if faces.ndim != 2 or faces.shape[1] != 3 or verts.ndim != 2 or verts.shape[1] != 3:
            raise SceneError("STEP Part 21 tessellation returned invalid array shapes.")
        if not np.isfinite(verts).all() or (np.abs(verts) > 3.4e38).any():
            raise SceneError("STEP Part 21 tessellation contains non-finite coordinates.")
        if faces.min() < 0 or faces.max() >= len(verts):
            raise SceneError("STEP Part 21 tessellation contains out-of-bounds indices.")
        part_tris = len(faces)
        part_verts = part_tris * 3 if has_colors else len(verts)
        base_v, first_tri = len(positions) // 3, len(indices) // 3
        if (
            base_v + part_verts > MAX_VERTICES
            or first_tri + part_tris > MAX_TRIANGLES
            or len(objects) + 1 > MAX_OBJECTS
        ):
            raise SceneError("STEP Part 21 scene exceeds geometry bounds.")
        if has_colors:
            positions.extend(verts[faces].reshape(-1).tolist())
            indices.extend(range(base_v, base_v + part_verts))
            if len(colors) == part_tris and colors.ndim == 2 and colors.shape[1] >= 3:
                scaled = np.clip(colors[:, :3].astype(np.float64) / 255.0, 0.0, 1.0)
                rgb = np.where((colors[:, 0] >= 0)[:, None], scaled, fallback_rgb)
            else:
                rgb = np.tile(fallback_rgb, (part_tris, 1))
            vertex_colors.extend(np.repeat(rgb, 3, axis=0).reshape(-1).tolist())
        else:
            positions.extend(verts.reshape(-1).tolist())
            indices.extend((faces + base_v).reshape(-1).tolist())
        name = label or f"Part {idx + 1}"
        objects.append({
            "id": f"part-{idx}", "name": name[:512], "first_triangle": first_tri,
            "triangle_count": part_tris, "properties": {"Part": name[:4096]},
        })
    if not indices:
        raise SceneError("STEP Part 21 file yielded zero valid triangles.")
    geometry: dict = {"positions": positions, "indices": indices}
    if has_colors:
        geometry["vertex_colors"] = vertex_colors
    return {
        "provenance": "step-part21-opencascade", "units": "mm", "up_axis": "z",
        "geometry": geometry, "objects": objects, "warnings": [],
    }
