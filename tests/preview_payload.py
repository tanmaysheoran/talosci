"""Strict reader for binary mesh preview payloads."""

import json
import struct
from typing import Any

import numpy as np


def read_preview(payload: bytes) -> dict[str, Any]:
    (length,) = struct.unpack_from("<I", payload)
    end = 4 + length
    preview = json.loads(payload[4:end].decode("utf-8"))
    assert preview["schema"] == "talos.mesh-preview.v1"
    start = (end + 3) // 4 * 4
    assert payload[end:start] == bytes(start - end)
    vectors = 3 * preview["vertex_count"]
    arrays = [
        ("positions", "<f4", vectors),
        ("normals", "<f4", vectors),
        ("indices", "<u4", 3 * preview["preview_triangle_count"]),
    ]
    if preview["has_vertex_colors"]:
        arrays.append(("vertex_colors", "<f4", vectors))
    for name, dtype, count in arrays:
        assert name not in preview
        preview[name] = np.frombuffer(payload, dtype=dtype, count=count, offset=start)
        start += 4 * count
    assert start == len(payload)
    return preview


def rgb_set(colors: Any) -> set[tuple[int, ...]]:
    rows = np.rint(np.asarray(colors, dtype=np.float64).reshape(-1, 3) * 255).astype(int)
    return {tuple(row) for row in rows.tolist()}
