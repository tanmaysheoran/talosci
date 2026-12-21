from __future__ import annotations

import math
import re
from pathlib import Path
from typing import Any

_RE_TIME = re.compile(r"^Time\s*=\s*([0-9eE.+\-]+)")
_RE_RESIDUAL = re.compile(
    r"Solving for (Ux|Uy|Uz|p|k|omega),\s*Initial residual\s*=\s*([0-9eE.+\-]+),\s*Final residual\s*=\s*([0-9eE.+\-]+)"
)
_RE_CELLS = re.compile(r"^\s*cells:\s*(\d+)", re.MULTILINE)
_RE_NON_ORTHO = re.compile(
    r"Mesh non-orthogonality Max:\s*([0-9eE.+\-]+)\s+average:\s*([0-9eE.+\-]+)"
)
_RE_SKEW = re.compile(r"Max skewness\s*=\s*([0-9eE.+\-]+)")


class CheckMeshMetrics:
    def __init__(
        self,
        *,
        cells: int,
        max_non_orthogonality: float,
        avg_non_orthogonality: float,
        max_skewness: float,
        mesh_ok: bool,
    ) -> None:
        self.cells = cells
        self.max_non_orthogonality = max_non_orthogonality
        self.avg_non_orthogonality = avg_non_orthogonality
        self.max_skewness = max_skewness
        self.mesh_ok = mesh_ok

    def quality_violations(
        self,
        *,
        max_non_ortho_limit: float = 65.0,
        max_skewness_limit: float = 4.0,
    ) -> list[str]:
        viols: list[str] = []
        if not self.mesh_ok:
            viols.append("checkMesh reported failed mesh topology checks")
        if self.max_non_orthogonality >= max_non_ortho_limit:
            viols.append(
                f"maxNonOrtho {self.max_non_orthogonality:.2f} >= limit {max_non_ortho_limit:.1f}"
            )
        if self.max_skewness >= max_skewness_limit:
            viols.append(f"maxSkewness {self.max_skewness:.2f} >= limit {max_skewness_limit:.1f}")
        return viols

    def to_dict(self) -> dict[str, Any]:
        return {
            "cells": self.cells,
            "max_non_orthogonality": round(self.max_non_orthogonality, 3),
            "avg_non_orthogonality": round(self.avg_non_orthogonality, 3),
            "max_skewness": round(self.max_skewness, 4),
            "mesh_ok": self.mesh_ok,
        }


def parse_checkmesh_output(stdout: str) -> CheckMeshMetrics:
    """Parse standard OpenFOAM `checkMesh` output into structured quality metrics."""
    cells_m = _RE_CELLS.search(stdout)
    cells = int(cells_m.group(1)) if cells_m else 0

    no_m = _RE_NON_ORTHO.search(stdout)
    max_no = float(no_m.group(1)) if no_m else 0.0
    avg_no = float(no_m.group(2)) if no_m else 0.0

    sk_m = _RE_SKEW.search(stdout)
    max_sk = float(sk_m.group(1)) if sk_m else 0.0

    mesh_ok = ("Mesh OK." in stdout) and ("Failed" not in stdout)
    return CheckMeshMetrics(
        cells=cells,
        max_non_orthogonality=max_no,
        avg_non_orthogonality=avg_no,
        max_skewness=max_sk,
        mesh_ok=mesh_ok,
    )


def parse_simplefoam_residuals(stdout: str) -> list[dict[str, float]]:
    """Parse per-iteration initial residuals from `simpleFoam` stdout."""
    history: list[dict[str, float]] = []
    cur: dict[str, float] | None = None

    for raw_line in stdout.splitlines():
        line = raw_line.strip()
        tm = _RE_TIME.match(line)
        if tm:
            if cur is not None and len(cur) > 1:
                history.append(cur)
            cur = {"iteration": float(tm.group(1))}
            continue
        if cur is not None:
            rm = _RE_RESIDUAL.search(line)
            if rm:
                field = rm.group(1)
                init_res = float(rm.group(2))
                cur[field] = init_res

    if cur is not None and len(cur) > 1:
        history.append(cur)
    return history


def _parse_coeff_header(lines: list[str]) -> dict[str, int]:
    cols: dict[str, int] = {}
    for raw in lines:
        s = raw.strip()
        if not s.startswith("#"):
            if s:
                break
            continue
        tokens = s.lstrip("#").strip().split()
        low_tokens = [t.lower() for t in tokens]
        if "time" in low_tokens and ("cd" in low_tokens or "cl" in low_tokens):
            cols = {tok.lower(): idx for idx, tok in enumerate(tokens)}
    return cols


def parse_force_coeffs(coeff_file: Path, tail_window: int = 50) -> dict[str, Any]:
    """Parse OpenFOAM `forceCoeffs` `coefficient.dat` by header, preserving Cl sign (negative = downforce)."""
    if not coeff_file.is_file():
        raise FileNotFoundError(f"OpenFOAM forceCoeffs output not found: {coeff_file}")

    lines = coeff_file.read_text(encoding="utf-8", errors="replace").splitlines()
    cols = _parse_coeff_header(lines)

    idx_time = cols.get("time", 0)
    idx_cd = cols.get("cd", 1)
    idx_cl = cols.get("cl", 3)
    idx_cm = cols.get("cmpitch", cols.get("cm", 5))

    rows: list[tuple[float, float, float, float]] = []
    for raw in lines:
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        need = max(idx_time, idx_cd, idx_cl) + 1
        if len(parts) < need:
            continue
        t_val = float(parts[idx_time])
        cd = float(parts[idx_cd])
        cl = float(parts[idx_cl])
        cm_pitch = float(parts[idx_cm]) if len(parts) > idx_cm else 0.0
        rows.append((t_val, cd, cl, cm_pitch))

    if not rows:
        raise ValueError(f"No force coefficient rows parsed from {coeff_file}")

    window = rows[-min(len(rows), max(tail_window, 5)) :]
    avg_cd = sum(r[1] for r in window) / len(window)
    avg_cl = sum(r[2] for r in window) / len(window)
    avg_cm = sum(r[3] for r in window) / len(window)

    std_cd = math.sqrt(sum((r[1] - avg_cd) ** 2 for r in window) / len(window))
    std_cl = math.sqrt(sum((r[2] - avg_cl) ** 2 for r in window) / len(window))

    l_over_d = (-avg_cl) / max(abs(avg_cd), 1e-6)
    forces_converged = std_cl < 0.015 and std_cd < 0.008

    return {
        "samples": len(rows),
        "window_samples": len(window),
        "cl": round(avg_cl, 5),
        "cd": round(abs(avg_cd), 5),
        "cm_pitch": round(avg_cm, 5),
        "l_over_d": round(l_over_d, 4),
        "std_cl_tail": round(std_cl, 6),
        "std_cd_tail": round(std_cd, 6),
        "forces_converged": forces_converged,
    }


