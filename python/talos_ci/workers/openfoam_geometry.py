from __future__ import annotations

import shutil
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from talos_ci.stl_tools import (
    UNIT_TO_MM,
    ascii_to_binary,
    scale_binary_stl,
    sniff_stl,
    stl_bbox,
)

MESH_PRESETS: dict[str, dict[str, Any]] = {
    "coarse": {
        "block_cells": (28, 16, 14),
        "surf_level": (2, 3),
        "feat_level": 3,
        "wake_level": 1,
        "add_layers": False,
        "n_layers": 0,
        "max_global_cells": 500_000,
    },
    "standard": {
        "block_cells": (44, 22, 18),
        "surf_level": (3, 4),
        "feat_level": 4,
        "wake_level": 2,
        "add_layers": True,
        "n_layers": 3,
        "max_global_cells": 2_000_000,
    },
    "fine": {
        "block_cells": (64, 32, 26),
        "surf_level": (4, 5),
        "feat_level": 5,
        "wake_level": 3,
        "add_layers": True,
        "n_layers": 5,
        "max_global_cells": 5_000_000,
    },
}


def _find_safe_location_in_mesh(
    bmin: list[float],
    bmax: list[float],
    domain_min: tuple[float, float, float],
    domain_max: tuple[float, float, float],
) -> tuple[float, float, float]:
    xmin, ymin, zmin = domain_min
    xmax, ymax, zmax = domain_max
    dx = max(xmax - xmin, 1e-3)
    dy = max(ymax - ymin, 1e-3)
    dz = max(zmax - zmin, 1e-3)
    pad = 0.05 * min(dx, dy, dz)

    cy_dom = 0.5 * (ymin + ymax)
    cz_dom = 0.5 * (zmin + zmax)

    candidates = [
        (xmin + 0.15 * dx, cy_dom, zmax - 0.15 * dz),
        (xmin + 0.12 * dx, cy_dom, cz_dom),
        (0.5 * (xmin + xmax), cy_dom, zmax - 0.12 * dz),
        (xmax - 0.15 * dx, cy_dom, zmax - 0.15 * dz),
        (xmin + 0.15 * dx, ymax - 0.15 * dy, zmax - 0.15 * dz),
    ]
    for pt in candidates:
        in_domain = (
            xmin + pad < pt[0] < xmax - pad
            and ymin + pad < pt[1] < ymax - pad
            and zmin + pad < pt[2] < zmax - pad
        )
        outside_body = (
            pt[0] < bmin[0] - pad
            or pt[0] > bmax[0] + pad
            or pt[1] < bmin[1] - pad
            or pt[1] > bmax[1] + pad
            or pt[2] < bmin[2] - pad
            or pt[2] > bmax[2] + pad
        )
        if in_domain and outside_body:
            return pt
    return (xmin + 0.1 * dx, ymin + 0.5 * dy, zmax - 0.1 * dz)

def _scale_to_meters(stl_path: Path, stl_units: str) -> float:
    units = stl_units.strip().lower()
    if units == "auto":
        bbox = stl_bbox(stl_path)
        if bbox is None:
            return 0.001
        bmin, bmax = bbox
        max_span = max(bmax[i] - bmin[i] for i in range(3))
        return 0.001 if max_span > 10.0 else 1.0
    if units not in UNIT_TO_MM:
        raise ValueError(f"Unknown stl_units '{stl_units}'. Use auto, mm, cm, m, or in.")
    return UNIT_TO_MM[units] * 0.001


def _prepare_surface_stl_meters(
    src_stl: Path,
    dest_stl: Path,
    stl_units: str = "auto",
) -> tuple[list[float], list[float], float]:
    from talos_ci.cad_tools import is_step_path, tessellate_step_bytes

    effective_src = src_stl
    tmp_step_dir: TemporaryDirectory[str] | None = None
    try:
        if is_step_path(str(src_stl)):
            tmp_step_dir = TemporaryDirectory(prefix="talos-of-step-")
            tessellate_step_bytes(
                src_stl.read_bytes(),
                Path(tmp_step_dir.name),
                filename=src_stl.name,
                quality="standard",
            )
            effective_src = Path(tmp_step_dir.name) / "combined.stl"

        fmt, _ = sniff_stl(effective_src)
        scale = _scale_to_meters(effective_src, stl_units)
        dest_stl.parent.mkdir(parents=True, exist_ok=True)
        if fmt == "ascii":
            ascii_to_binary(effective_src, dest_stl, scale=scale)
        elif fmt == "binary":
            if abs(scale - 1.0) > 1e-9:
                scale_binary_stl(effective_src, dest_stl, scale=scale)
            else:
                shutil.copy2(effective_src, dest_stl)
        else:
            raise ValueError(f"Input CAD is neither a valid STL nor STEP/IGES file: {src_stl}")
    finally:
        if tmp_step_dir is not None:
            tmp_step_dir.cleanup()

    bbox = stl_bbox(dest_stl)
    if bbox is None:
        return ([0.0, -0.5, 0.5], [0.5, 0.5, 1.0], scale)
    return (bbox[0], bbox[1], scale)


