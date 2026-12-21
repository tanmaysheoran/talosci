"""Shared OpenFOAM dictionary, force-coefficient, and residual parsers."""

from __future__ import annotations

import re
from pathlib import Path
from typing import Any

from talos_ci.workers.aero_openfoam import (
    _RE_RESIDUAL,
    _RE_TIME,
    _parse_coeff_header,
    parse_checkmesh_output,
    parse_force_coeffs,
    parse_simplefoam_residuals,
)

from .openfoam_fields import (  # noqa: F401
    extract_surface_field_bundle,
    parse_legacy_vtk_polydata,
    parse_xml_vtp_polydata,
)

_RE_LINE_COMMENT = re.compile(r"//[^\n]*")
_RE_BLOCK_COMMENT = re.compile(r"/\*.*?\*/", re.DOTALL)
_RE_KV = re.compile(r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s+([^;{}\n]+?)\s*;", re.MULTILINE)
_RE_SAFE_SOLVER = re.compile(r"^[a-zA-Z][a-zA-Z0-9_-]{1,63}$")


def strip_foam_comments(text: str) -> str:
    no_block = _RE_BLOCK_COMMENT.sub("", text)
    return _RE_LINE_COMMENT.sub("", no_block)


def _extract_brace_block(text: str, key: str) -> str | None:
    pattern = re.compile(rf"\b{re.escape(key)}\s*\{{", re.MULTILINE)
    m = pattern.search(text)
    if not m:
        return None
    depth = 1
    i = m.end()
    start = i
    while i < len(text) and depth > 0:
        ch = text[i]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return text[start:i]
        i += 1
    return None


def _top_level_block_keys(block_body: str) -> list[str]:
    keys: list[str] = []
    depth = 0
    token: list[str] = []
    i = 0
    n = len(block_body)
    while i < n:
        ch = block_body[i]
        if ch == "{":
            if depth == 0:
                candidate = "".join(token).strip().split()
                if candidate:
                    name = candidate[-1].strip('"\'')
                    if name and not name.startswith("#"):
                        keys.append(name)
            token.clear()
            depth += 1
        elif ch == "}":
            depth = max(0, depth - 1)
            token.clear()
        elif ch == ";" and depth == 0:
            token.clear()
        elif depth == 0:
            token.append(ch)
        i += 1
    return keys


def parse_control_dict(text: str) -> dict[str, Any]:
    """Extract `application`, `endTime`, `deltaT`, `startFrom`, and `functions` names from controlDict."""
    cleaned = strip_foam_comments(text)
    values: dict[str, str] = {}
    for m in _RE_KV.finditer(cleaned):
        key, val = m.group(1), m.group(2).strip().strip('"\'')
        if key not in values:
            values[key] = val

    fn_block = _extract_brace_block(cleaned, "functions")
    function_objects = _top_level_block_keys(fn_block) if fn_block else []

    end_time: float | str | None = values.get("endTime")
    if isinstance(end_time, str):
        try:
            end_time = float(end_time)
            if end_time.is_integer():
                end_time = int(end_time)
        except ValueError:
            pass

    return {
        "application": values.get("application"),
        "start_from": values.get("startFrom"),
        "end_time": end_time,
        "delta_t": values.get("deltaT"),
        "function_objects": function_objects,
    }


def validate_solver_name(solver: str | None) -> str:
    if not solver or not _RE_SAFE_SOLVER.fullmatch(solver):
        raise ValueError(f"Invalid or unsafe OpenFOAM solver application name: {solver!r}")
    return solver


def parse_u_patches(text: str) -> list[str]:
    """Extract boundary patch names from `0/U` (or `0.orig/U`)."""
    cleaned = strip_foam_comments(text)
    bf = _extract_brace_block(cleaned, "boundaryField")
    if not bf:
        return []
    return _top_level_block_keys(bf)


def find_force_coeff_files(case_dir: Path) -> list[Path]:
    post = case_dir / "postProcessing"
    if not post.is_dir():
        return []
    found: list[Path] = []
    for pattern in ("*/*/coefficient.dat", "*/*/forceCoeffs.dat"):
        found.extend(sorted(post.glob(pattern)))
    return found


def parse_solver_info_residuals(case_dir: Path) -> list[dict[str, float]]:
    """Parse OpenFOAM `solverInfo.dat` if present under `postProcessing/`."""
    post = case_dir / "postProcessing"
    if not post.is_dir():
        return []
    files = sorted(post.glob("*/*/solverInfo.dat"))
    if not files:
        return []
    lines = files[0].read_text(encoding="utf-8", errors="replace").splitlines()
    cols: dict[str, int] = {}
    for raw in lines:
        s = raw.strip()
        if not s.startswith("#"):
            if s:
                break
            continue
        toks = s.lstrip("#").strip().split()
        if any(t.lower() == "time" for t in toks):
            cols = {t: idx for idx, t in enumerate(toks)}
    if not cols:
        return []

    history: list[dict[str, float]] = []
    time_idx = next((idx for name, idx in cols.items() if name.lower() == "time"), 0)
    field_cols = {
        name.replace("_initial", ""): idx
        for name, idx in cols.items()
        if name.endswith("_initial")
    }
    for raw in lines:
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        if len(parts) <= time_idx:
            continue
        try:
            row: dict[str, float] = {"iteration": float(parts[time_idx])}
        except ValueError:
            continue
        for fname, idx in field_cols.items():
            if idx < len(parts):
                try:
                    row[fname] = float(parts[idx])
                except ValueError:
                    pass
        if len(row) > 1:
            history.append(row)
    return history


class IncrementalResidualParser:
    """Stateful line-by-line parser emitting per-iteration residual dicts live from solver stdout."""

    def __init__(self) -> None:
        self._cur: dict[str, float] | None = None

    def feed(self, line: str) -> dict[str, float] | None:
        s = line.strip()
        if not s:
            return None
        tm = _RE_TIME.match(s)
        if tm:
            completed = self._cur if (self._cur is not None and len(self._cur) > 1) else None
            self._cur = {"iteration": float(tm.group(1))}
            return completed
        if self._cur is not None:
            rm = _RE_RESIDUAL.search(s)
            if rm:
                self._cur[rm.group(1)] = float(rm.group(2))
        return None

    def flush(self) -> dict[str, float] | None:
        completed = self._cur if (self._cur is not None and len(self._cur) > 1) else None
        self._cur = None
        return completed


def parse_force_coeffs_history(coeff_file: Path, max_points: int = 500) -> list[dict[str, float]]:
    """Return full time/iteration history of `(iteration, cl, cd, cm_pitch, l_over_d)`."""
    if not coeff_file.is_file():
        return []
    lines = coeff_file.read_text(encoding="utf-8", errors="replace").splitlines()
    cols = _parse_coeff_header(lines)
    idx_time = cols.get("time", 0)
    idx_cd = cols.get("cd", 1)
    idx_cl = cols.get("cl", 3)
    idx_cm = cols.get("cmpitch", cols.get("cm", 5))
    need = max(idx_time, idx_cd, idx_cl) + 1

    rows: list[dict[str, float]] = []
    for raw in lines:
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        if len(parts) < need:
            continue
        try:
            t_val = float(parts[idx_time])
            cd = abs(float(parts[idx_cd]))
            cl = float(parts[idx_cl])
            cm = float(parts[idx_cm]) if len(parts) > idx_cm else 0.0
        except ValueError:
            continue
        rows.append(
            {
                "iteration": t_val,
                "cl": round(cl, 5),
                "cd": round(cd, 5),
                "cm_pitch": round(cm, 5),
                "l_over_d": round((-cl) / max(cd, 1e-6), 4),
            }
        )
    if len(rows) > max_points > 1:
        step = max(1, len(rows) // max_points)
        sampled = rows[::step]
        if sampled[-1] != rows[-1]:
            sampled.append(rows[-1])
        return sampled
    return rows


def parse_latest_force_coeff_row(case_dir: Path) -> dict[str, float] | None:
    """Read the last valid row of the first forceCoeffs file for live telemetry polling."""
    files = find_force_coeff_files(case_dir)
    if not files:
        return None
    coeff_file = files[0]
    try:
        lines = coeff_file.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return None
    cols = _parse_coeff_header(lines)
    idx_time = cols.get("time", 0)
    idx_cd = cols.get("cd", 1)
    idx_cl = cols.get("cl", 3)
    idx_cm = cols.get("cmpitch", cols.get("cm", 5))
    need = max(idx_time, idx_cd, idx_cl) + 1
    for raw in reversed(lines):
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        if len(parts) < need:
            continue
        try:
            t_val = float(parts[idx_time])
            cd = abs(float(parts[idx_cd]))
            cl = float(parts[idx_cl])
            cm = float(parts[idx_cm]) if len(parts) > idx_cm else 0.0
            return {
                "iteration": t_val,
                "cl": round(cl, 5),
                "cd": round(cd, 5),
                "cm_pitch": round(cm, 5),
                "l_over_d": round((-cl) / max(cd, 1e-6), 4),
            }
        except ValueError:
            continue
    return None


__all__ = [
    "IncrementalResidualParser",
    "extract_surface_field_bundle",
    "find_force_coeff_files",
    "parse_checkmesh_output",
    "parse_control_dict",
    "parse_force_coeffs",
    "parse_force_coeffs_history",
    "parse_latest_force_coeff_row",
    "parse_legacy_vtk_polydata",
    "parse_simplefoam_residuals",
    "parse_solver_info_residuals",
    "parse_u_patches",
    "strip_foam_comments",
    "validate_solver_name",
]
