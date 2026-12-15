"""STL format detection, ASCII-to-binary conversion, and unit scaling (NumPy)."""

from __future__ import annotations

import struct
from pathlib import Path
from typing import Literal

import numpy as np

STL_HEADER_LEN = 80
STL_PREAMBLE_LEN = 84
STL_TRIANGLE_BYTES = 50

BINARY_STL_DTYPE = np.dtype(
    [
        ("normal", "<f4", (3,)),
        ("v0", "<f4", (3,)),
        ("v1", "<f4", (3,)),
        ("v2", "<f4", (3,)),
        ("attr", "<u2"),
    ]
)

UNIT_TO_MM: dict[str, float] = {
    "mm": 1.0,
    "cm": 10.0,
    "m": 1000.0,
    "in": 25.4,
}

StlFormat = Literal["binary", "ascii", "invalid"]


def _looks_like_ascii_stl(sample: bytes) -> bool:
    stripped = sample.lstrip()
    if not stripped[:6].lower().startswith(b"solid"):
        return False
    if b"\x00" in sample:
        return False
    low = stripped.lower()
    return b"facet" in low and b"vertex" in low


def sniff_stl(source: Path | bytes | bytearray | memoryview) -> tuple[StlFormat, int | None]:
    """Detect whether an STL is binary, ASCII, or invalid.

    Mirrors Rust's binary detection (`size >= 84 && size >= 84 + 50 * n`) so binary
    STLs whose 80-byte header happens to begin with "solid" are still classified
    as binary.
    """
    if isinstance(source, Path):
        size = source.stat().st_size
        with source.open("rb") as fh:
            head = fh.read(min(size, 4096))
    else:
        raw = bytes(source)
        size = len(raw)
        head = raw[: min(size, 4096)]

    if size >= STL_PREAMBLE_LEN:
        tri_count = struct.unpack_from("<I", head, STL_HEADER_LEN)[0]
        expected_min = STL_PREAMBLE_LEN + tri_count * STL_TRIANGLE_BYTES
        if size == expected_min:
            return "binary", int(tri_count)
        if size > expected_min and not _looks_like_ascii_stl(head):
            return "binary", int(tri_count)

    if _looks_like_ascii_stl(head):
        return "ascii", None

    # Handle tiny valid ASCII STLs whose vertices appear slightly later or empty solid
    stripped = head.lstrip()
    if stripped[:6].lower().startswith(b"solid") and b"\x00" not in head:
        if isinstance(source, Path):
            text = source.read_bytes()
        else:
            text = bytes(source)
        if b"\x00" not in text and (b"endsolid" in text.lower() or b"facet" in text.lower()):
            return "ascii", None

    return "invalid", None


def write_binary_stl_arrays(
    out_path: Path,
    v0: np.ndarray,
    v1: np.ndarray,
    v2: np.ndarray,
    header_text: str = "talos-binary-stl",
) -> int:
    """Write a binary STL from `(N, 3)` float32 vertex arrays with computed outward normals."""
    v0_f = np.ascontiguousarray(v0, dtype=np.float32)
    v1_f = np.ascontiguousarray(v1, dtype=np.float32)
    v2_f = np.ascontiguousarray(v2, dtype=np.float32)
    n = len(v0_f)

    arr = np.zeros(n, dtype=BINARY_STL_DTYPE)
    if n > 0:
        cross = np.cross(v1_f - v0_f, v2_f - v0_f)
        norms = np.linalg.norm(cross, axis=1, keepdims=True)
        safe_norms = np.where(norms > 1e-12, norms, 1.0)
        normals = np.where(norms > 1e-12, cross / safe_norms, 0.0).astype(np.float32)
        arr["normal"] = normals
        arr["v0"] = v0_f
        arr["v1"] = v1_f
        arr["v2"] = v2_f
    arr["attr"] = 0

    header = header_text.encode("ascii", errors="ignore")[:STL_HEADER_LEN].ljust(
        STL_HEADER_LEN, b"\x00"
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("wb") as fh:
        fh.write(header)
        fh.write(struct.pack("<I", n))
        fh.write(arr.tobytes())
    return n


def write_binary_stl(
    out_path: Path,
    tris: list[tuple[np.ndarray, np.ndarray, np.ndarray]],
    header_text: str = "talos-parametric-wing",
) -> int:
    """Write raw binary STL bytes from a list of `(v0, v1, v2)` triangles."""
    if not tris:
        empty = np.zeros((0, 3), dtype=np.float32)
        return write_binary_stl_arrays(out_path, empty, empty, empty, header_text=header_text)
    v0 = np.array([t[0] for t in tris], dtype=np.float32)
    v1 = np.array([t[1] for t in tris], dtype=np.float32)
    v2 = np.array([t[2] for t in tris], dtype=np.float32)
    return write_binary_stl_arrays(out_path, v0, v1, v2, header_text=header_text)


def read_binary_stl_arrays(src: Path) -> tuple[np.ndarray, np.ndarray, np.ndarray, bytes]:
    """Read `(v0, v1, v2, header)` from a binary STL."""
    raw = src.read_bytes()
    if len(raw) < STL_PREAMBLE_LEN:
        raise ValueError(f"File too small to be a binary STL: {src}")
    header = raw[:STL_HEADER_LEN]
    n = struct.unpack_from("<I", raw, STL_HEADER_LEN)[0]
    expected = STL_PREAMBLE_LEN + n * STL_TRIANGLE_BYTES
    if len(raw) < expected:
        raise ValueError(f"Truncated binary STL ({len(raw)} < {expected} bytes): {src}")
    arr = np.frombuffer(raw, dtype=BINARY_STL_DTYPE, count=n, offset=STL_PREAMBLE_LEN)
    return (
        np.array(arr["v0"], dtype=np.float32, copy=True),
        np.array(arr["v1"], dtype=np.float32, copy=True),
        np.array(arr["v2"], dtype=np.float32, copy=True),
        header,
    )


def parse_ascii_stl(src: Path) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Parse an ASCII STL into `(v0, v1, v2)` float32 arrays."""
    verts: list[tuple[float, float, float]] = []
    with src.open("r", encoding="utf-8", errors="replace") as fh:
        for line in fh:
            stripped = line.strip()
            if not stripped:
                continue
            low = stripped.lower()
            if low.startswith("vertex "):
                parts = stripped.split()
                if len(parts) < 4:
                    raise ValueError(f"Malformed ASCII STL vertex line: {stripped!r}")
                verts.append((float(parts[1]), float(parts[2]), float(parts[3])))
    if len(verts) % 3 != 0:
        raise ValueError(f"ASCII STL vertex count ({len(verts)}) is not a multiple of 3.")
    if not verts:
        empty = np.zeros((0, 3), dtype=np.float32)
        return empty, empty, empty
    arr = np.asarray(verts, dtype=np.float64).reshape(-1, 3, 3)
    return arr[:, 0, :], arr[:, 1, :], arr[:, 2, :]


def ascii_to_binary(src: Path, dest: Path, scale: float = 1.0) -> dict:
    """Convert an ASCII STL to binary STL, optionally scaling coordinates."""
    v0, v1, v2 = parse_ascii_stl(src)
    if scale != 1.0:
        v0 = v0 * scale
        v1 = v1 * scale
        v2 = v2 * scale
    count = write_binary_stl_arrays(dest, v0, v1, v2, header_text="talos-normalized-binary-stl")
    return {
        "converted_from_ascii": True,
        "scale": scale,
        "triangle_count": count,
    }


def scale_binary_stl(src: Path, dest: Path, scale: float) -> dict:
    """Scale a binary STL by `scale` and write canonical normals to `dest`."""
    v0, v1, v2, header = read_binary_stl_arrays(src)
    v0_s = (v0.astype(np.float64) * scale).astype(np.float32)
    v1_s = (v1.astype(np.float64) * scale).astype(np.float32)
    v2_s = (v2.astype(np.float64) * scale).astype(np.float32)
    header_str = header.decode("ascii", errors="ignore").rstrip("\x00") or "talos-scaled-stl"
    count = write_binary_stl_arrays(dest, v0_s, v1_s, v2_s, header_text=header_str)
    return {
        "converted_from_ascii": False,
        "scale": scale,
        "triangle_count": count,
    }


def stl_bbox(src: Path) -> tuple[list[float], list[float]] | None:
    """Return `(bbox_min, bbox_max)` for a binary or ASCII STL."""
    fmt, _ = sniff_stl(src)
    if fmt == "binary":
        v0, v1, v2, _ = read_binary_stl_arrays(src)
    elif fmt == "ascii":
        v0, v1, v2 = parse_ascii_stl(src)
    else:
        return None
    if len(v0) == 0:
        return ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0])
    pts = np.concatenate([v0, v1, v2], axis=0)
    return (
        [float(x) for x in pts.min(axis=0)],
        [float(x) for x in pts.max(axis=0)],
    )
