from __future__ import annotations

import hashlib
import math
import struct
from pathlib import Path

SEED = 21013


def noise(name: str, size: int) -> bytes:
    return hashlib.shake_256(f"{SEED}:{name}".encode()).digest(size)


def surface(columns: int = 60, rows: int = 24) -> bytes:
    def point(column: int, row: int) -> tuple[float, float, float]:
        x, y = 1200.0 * column / columns, 350.0 * row / rows
        return x, y, 40.0 * math.sin(x / 190.0) * math.cos(y / 110.0)

    triangles = []
    for column in range(columns):
        for row in range(rows):
            a, b = point(column, row), point(column + 1, row)
            c, d = point(column + 1, row + 1), point(column, row + 1)
            triangles += [(a, b, c), (a, c, d)]
    header = b"deterministic crash qualification surface".ljust(80, b" ")
    body = b"".join(
        struct.pack("<12fH", 0.0, 0.0, 0.0, *(axis for corner in triangle for axis in corner), 0)
        for triangle in triangles
    )
    return header + struct.pack("<I", len(triangles)) + body


def build() -> dict[str, bytes]:
    return {
        "a.txt": b"baseline text\n",
        "a2.txt": b"edited text\n",
        "side.txt": b"side branch text\n",
        "tool.sh": b"#!/bin/sh\necho qualified\n",
        "independent.txt": b"independent working-copy edit\n",
        "data.bin": noise("data", 3 << 20),
        "new.bin": noise("new", 1 << 20),
        "fresh.bin": noise("fresh", 90_000),
        "fresh-small.bin": noise("fresh-small", 6_000),
        "receipt-in.bin": noise("receipt-in", 20_000),
        "receipt-out.bin": noise("receipt-out", 30_000),
        "wing.stl": surface(),
    }


def write(directory: Path) -> None:
    directory.mkdir(parents=True)
    for name, content in build().items():
        (directory / name).write_bytes(content)
