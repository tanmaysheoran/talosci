from __future__ import annotations

import io
import logging

import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq

from talos_ci.vcs import TalosRepository

logger = logging.getLogger(__name__)


def _load_parquet_traces_by_circuit(
    repo: TalosRepository, rev: str, rel_path: str = "build/lap_traces.parquet"
) -> dict[str, dict[str, np.ndarray]]:
    try:
        raw = repo.read_snapshot_file(rev, rel_path)
    except RuntimeError:
        return {}
    try:
        table = pq.read_table(io.BytesIO(raw))
    except (OSError, pa.ArrowInvalid, ValueError):
        return {}

    cols = table.to_pydict()
    circuits_col = cols.get("circuit", [])
    if not circuits_col:
        return {}

    grouped_idx: dict[str, list[int]] = {}
    for i, cname in enumerate(circuits_col):
        grouped_idx.setdefault(str(cname), []).append(i)

    out: dict[str, dict[str, np.ndarray]] = {}
    numeric_cols = [
        "distance_m",
        "x_m",
        "y_m",
        "speed_ms",
        "ax_g",
        "ay_g",
        "downforce_n",
        "drag_n",
        "throttle",
        "brake",
    ]
    for cname, idxs in grouped_idx.items():
        idx_arr = np.array(idxs, dtype=np.int64)
        entry: dict[str, np.ndarray] = {}
        for col_name in numeric_cols:
            if col_name in cols:
                entry[col_name] = np.asarray(cols[col_name], dtype=np.float64)[idx_arr]
        out[cname] = entry
    return out


def _cumulative_time(dist: np.ndarray, speed: np.ndarray) -> np.ndarray:
    n = len(dist)
    t = np.zeros(n, dtype=np.float64)
    if n < 2:
        return t
    ds = np.diff(dist)
    v_avg = np.maximum(0.5 * (speed[:-1] + speed[1:]), 0.5)
    t[1:] = np.cumsum(np.maximum(ds, 0.0) / v_avg)
    return t


def _align_circuit_trace_diff(
    base_tr: dict[str, np.ndarray] | None,
    head_tr: dict[str, np.ndarray] | None,
    max_points: int = 240,
) -> list[dict[str, float]]:
    ref = head_tr if head_tr is not None else base_tr
    if ref is None or "distance_m" not in ref or len(ref["distance_m"]) == 0:
        return []

    dist_ref = ref["distance_m"]
    n = len(dist_ref)
    if n > max_points:
        sample_idx = np.unique(np.linspace(0, n - 1, max_points).round().astype(np.int64))
    else:
        sample_idx = np.arange(n, dtype=np.int64)

    s_pts = dist_ref[sample_idx]
    x_pts = ref["x_m"][sample_idx] if "x_m" in ref else np.zeros_like(s_pts)
    y_pts = ref["y_m"][sample_idx] if "y_m" in ref else np.zeros_like(s_pts)

    def interp_trace(tr: dict[str, np.ndarray] | None) -> dict[str, np.ndarray]:
        if tr is None or len(tr.get("distance_m", [])) == 0:
            z = np.zeros_like(s_pts)
            return {
                "speed_ms": z,
                "time_s": z,
                "ax_g": z,
                "ay_g": z,
                "downforce_n": z,
            }
        d = tr["distance_m"]
        spd = tr["speed_ms"]
        t_cum = _cumulative_time(d, spd)
        return {
            "speed_ms": np.interp(s_pts, d, spd),
            "time_s": np.interp(s_pts, d, t_cum),
            "ax_g": np.interp(s_pts, d, tr["ax_g"]),
            "ay_g": np.interp(s_pts, d, tr["ay_g"]),
            "downforce_n": np.interp(s_pts, d, tr["downforce_n"]),
        }

    b = interp_trace(base_tr)
    h = interp_trace(head_tr)

    rows: list[dict[str, float]] = []
    for i in range(len(s_pts)):
        b_kmh = float(b["speed_ms"][i] * 3.6)
        h_kmh = float(h["speed_ms"][i] * 3.6)
        dt_s = float(h["time_s"][i] - b["time_s"][i])
        rows.append(
            {
                "distance_m": round(float(s_pts[i]), 2),
                "x_m": round(float(x_pts[i]), 2),
                "y_m": round(float(y_pts[i]), 2),
                "base_speed_kmh": round(b_kmh, 2),
                "head_speed_kmh": round(h_kmh, 2),
                "delta_speed_kmh": round(h_kmh - b_kmh, 2),
                "base_time_s": round(float(b["time_s"][i]), 4),
                "head_time_s": round(float(h["time_s"][i]), 4),
                "delta_time_s": round(dt_s, 4),
                "base_ax_g": round(float(b["ax_g"][i]), 3),
                "base_ay_g": round(float(b["ay_g"][i]), 3),
                "head_ax_g": round(float(h["ax_g"][i]), 3),
                "head_ay_g": round(float(h["ay_g"][i]), 3),
                "base_downforce_n": round(float(b["downforce_n"][i]), 1),
                "head_downforce_n": round(float(h["downforce_n"][i]), 1),
            }
        )
    return rows


