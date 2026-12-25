"""Source parts, colors and preview files for tessellated CAD models."""

from __future__ import annotations

import hashlib
import io
import json
import struct
from importlib import metadata
from pathlib import Path
from typing import Any, NamedTuple

import numpy as np

from talos_ci import _native
from talos_ci.stl_tools import write_binary_stl_arrays

CACHE_REVISION = 3
MAX_PREVIEW_STL_BYTES = 2 * 1024**3
UNCOLORED_RGB = (204, 204, 204)


class SourcePart(NamedTuple):
    """One CAD part with a color row per triangle; uncolored rows are negative."""

    name: str
    mesh: Any
    colors: np.ndarray


def cache_name(content_hash: str, quality: str, **settings: Any) -> str:
    """Name a tessellation cache entry after everything that determines its contents."""
    try:
        backend = metadata.version("cascadio")
    except metadata.PackageNotFoundError:
        backend = None
    inputs = json.dumps(
        {"revision": CACHE_REVISION, "backend": backend, **settings}, sort_keys=True
    )
    return f"{content_hash}_{quality}_{hashlib.sha256(inputs.encode()).hexdigest()[:16]}"


def load_cad_glb(data: bytes) -> Any:
    """Keep floating-point color factors associated with their original material index."""
    import trimesh

    magic, version, size, length, kind = struct.unpack_from("<4sIII4s", data)
    if (magic, version, size, kind) != (b"glTF", 2, len(data), b"JSON") or length > size - 20:
        raise ValueError("Invalid tessellated GLB header.")
    header = json.loads(data[20 : 20 + length])
    if any("uri" in item for key in ("buffers", "images") for item in header.get(key, ())):
        raise ValueError("CAD tessellation contains a reference outside the embedded buffers.")
    factors = {}
    for index, mat in enumerate(header.get("materials", ())):
        name = f"talos-cad-material-{index}"
        mat["name"] = name
        pbr = mat.get("pbrMetallicRoughness", {})
        if "baseColorFactor" in pbr and "baseColorTexture" not in pbr:
            factors[name] = np.asarray(pbr["baseColorFactor"], dtype=np.float64)

    payload = json.dumps(header, separators=(",", ":")).encode()
    payload += b" " * (-len(payload) % 4)
    size += len(payload) - length
    tagged = struct.pack("<4sIII4s", magic, version, size, len(payload), kind)
    loaded = trimesh.load(io.BytesIO(tagged + payload + data[20 + length :]), file_type="glb")
    for geometry in getattr(loaded, "geometry", {"body": loaded}).values():
        material = getattr(getattr(geometry, "visual", None), "material", None)
        factor = factors.get(getattr(material, "name", None))
        if factor is not None:
            geometry.metadata["talos_linear_factor"] = factor
    return loaded


def material_rgb(geometry: Any) -> tuple[int, int, int] | None:
    """Return the 8-bit sRGB color of a glTF material, or None when it has no plain color."""
    material = getattr(getattr(geometry, "visual", None), "material", None)
    factor = geometry.metadata.get(
        "talos_linear_factor", getattr(material, "baseColorFactor", None)
    )
    if factor is None or getattr(material, "baseColorTexture", None) is not None:
        return None
    values = np.asarray(factor)
    linear = values.astype(np.float64).reshape(-1)[:3]
    if values.dtype.kind in "iu":
        linear = linear / np.iinfo(values.dtype).max
    if len(linear) != 3 or not np.isfinite(linear).all():
        return None
    linear = np.clip(linear, 0.0, 1.0)
    curved = 1.055 * np.power(linear, 1.0 / 2.4) - 0.055
    red, green, blue = np.rint(np.where(linear <= 0.0031308, linear * 12.92, curved) * 255)
    return int(red), int(green), int(blue)


def _join(name: str, pieces: list[tuple[Any, Any]]) -> SourcePart:
    import trimesh

    vertices, faces, colors = [], [], []
    offset = 0
    for geometry, transform in pieces:
        piece = trimesh.Trimesh(vertices=geometry.vertices, faces=geometry.faces, process=False)
        if transform is not None:
            piece.apply_transform(transform)
        vertices.append(np.asarray(piece.vertices))
        faces.append(np.asarray(piece.faces, dtype=np.int64) + offset)
        rgb = material_rgb(geometry) or (-1, -1, -1)
        colors.append(np.tile(np.array(rgb, dtype=np.int16), (len(piece.faces), 1)))
        offset += len(piece.vertices)
    mesh = trimesh.Trimesh(
        vertices=np.concatenate(vertices), faces=np.concatenate(faces), process=False
    )
    return SourcePart(name, mesh, np.concatenate(colors))


def source_parts(loaded: Any, fallback_name: str) -> list[SourcePart]:
    """Collect parts from a loaded GLB, joining the per-material pieces of each part."""
    import trimesh

    if not isinstance(loaded, trimesh.Scene):
        if len(getattr(loaded, "faces", ())) == 0:
            return []
        return [_join(fallback_name, [(loaded, None)])]

    parents = loaded.graph.transforms.parents
    groups: dict[str, list[tuple[Any, Any]]] = {}
    for index, node in enumerate(loaded.graph.nodes_geometry):
        transform, geometry_name = loaded.graph[node]
        geometry = loaded.geometry.get(geometry_name)
        if geometry is None or len(getattr(geometry, "faces", ())) == 0:
            continue
        owner = node
        if geometry.metadata.get("from_gltf_primitive"):
            parent = parents.get(node)
            if parent is not None and parent != loaded.graph.base_frame:
                owner = parent
        label = str(owner or geometry_name or f"part_{index}")
        groups.setdefault(label, []).append((geometry, transform))
    return [_join(name, pieces) for name, pieces in groups.items()]


def write_colored_stl(
    path: Path, v0: np.ndarray, v1: np.ndarray, v2: np.ndarray, colors: np.ndarray
) -> bool:
    """Cache preview geometry and matching sRGB8 rows in the same triangle order."""
    colored = colors[:, 0] >= 0
    if len(colors) != len(v0) or not colored.any():
        return False
    rgb = np.where(colored[:, None], colors, UNCOLORED_RGB)
    write_binary_stl_arrays(path, v0, v1, v2, header_text="talos-cad-rgb8-v1")
    path.with_suffix(".rgb").write_bytes(np.clip(rgb, 0, 255).astype(np.uint8).tobytes())
    return True


def cache_digests(directory: Path, manifest: dict[str, Any]) -> dict[str, str]:
    """Bind cache members to their contents and disallow redirects outside the entry."""
    files = {"combined.stl", manifest["preview_file"]}
    for item in manifest["parts"]:
        files.update((item["stl_file"], item["preview_file"]))
    files.update(
        str(Path(name).with_suffix(".rgb")) for name in list(files) if name.endswith(".preview.stl")
    )
    receipts = {}
    for name in sorted(files):
        path = directory / name
        if (
            not path.is_relative_to(directory)
            or ".." in path.parts
            or path.resolve() != directory.resolve() / name
        ):
            raise ValueError("Invalid CAD cache path.")
        if not path.is_file() or path.stat().st_size > MAX_PREVIEW_STL_BYTES:
            raise ValueError("Invalid CAD cache member.")
        with path.open("rb") as stream:
            receipts[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    return receipts


def stl_preview(path: Path, *, max_triangles: int, original: bool = False) -> Any:
    """Decode a binary STL file with the preview algorithm used for stored meshes."""
    size = path.stat().st_size
    if size > MAX_PREVIEW_STL_BYTES:
        raise _native.PreviewLimitError(
            f"The tessellated model is {size} bytes, above the preview limit of "
            f"{MAX_PREVIEW_STL_BYTES}."
        )
    data = path.read_bytes()
    if data.startswith(b"talos-cad-rgb8-v1"):
        sidecar = path.with_suffix(".rgb")
        if sidecar.is_symlink() or sidecar.stat().st_size != ((size - 84) // 50) * 3:
            raise ValueError("CAD color rows and triangle count disagree.")
        return _native.preview_stl(data, max_triangles, original, face_rgb=sidecar.read_bytes())
    return _native.preview_stl(data, max_triangles, original)


def preview_file(cache_dir: Path, manifest: dict[str, Any], part: str | None) -> Path:
    """Select the preview STL for a whole model or for one part, by ID before name."""
    if not part:
        return cache_dir / manifest["preview_file"]
    parts = manifest.get("parts", [])
    matches = [item for item in parts if item["id"] == part]
    matches = matches or [item for item in parts if item["name"] == part]
    if not matches:
        raise LookupError(f"Assembly part not found: {part}")
    if len(matches) > 1:
        raise LookupError(f"Several assembly parts are named {part}. Select one by ID.")
    return cache_dir / matches[0]["preview_file"]
