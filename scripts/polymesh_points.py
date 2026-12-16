"""Read OpenFOAM binary polyMesh point coordinates without copying the payload."""

import re
from os import fstat
from pathlib import Path

import numpy as np


def open_points(path: Path) -> np.memmap:
    """Map the N x 3 little-endian float64 array, starting at the first payload byte."""
    with path.open("rb") as stream:
        head = stream.read(8192)
        header = re.search(rb"\bFoamFile\s*\{([^}]*)\}", head)
        if header is None or not re.search(rb"\bformat\s+binary\s*;", header[1]):
            raise ValueError(f"{path}: not a binary OpenFOAM file")
        arch = re.search(rb'\barch\s+(?:"([^"]*)"|([^;"]+))\s*;', header[1])
        if arch is not None:
            declaration = arch[1] if arch[1] is not None else arch[2]
            if re.search(rb"\bMSB\b", declaration):
                raise ValueError(f"{path}: big-endian point coordinates are not supported")
            scalar = re.search(rb"\bscalar\s*=\s*(\d+)\b", declaration)
            if scalar is not None and scalar[1] != b"64":
                raise ValueError(f"{path}: {scalar[1].decode()}-bit scalars are not supported")
        point_list = re.match(
            rb"(?:\s|/\*.*?\*/|//[^\n]*\n)*(\d+)\s*\(", head[header.end() :], re.DOTALL
        )
        if point_list is None:
            raise ValueError(f"{path}: point count not found")
        count, offset = int(point_list[1]), header.end() + point_list.end()
        end = offset + 24 * count
        # The list terminator must still be present after the declared payload.
        if end < fstat(stream.fileno()).st_size:
            stream.seek(end)
            if re.match(rb"\s*\)", stream.read(8192)):
                return np.memmap(stream, dtype="<f8", mode="r", offset=offset, shape=(count, 3))
        raise ValueError(f"{path}: truncated point data or missing list terminator")
