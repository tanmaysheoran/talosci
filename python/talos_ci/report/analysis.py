"""Shared physics, geometry, telemetry trace, DAG, and audit analysis helpers.

Used consistently by the FastAPI server (`talos ui`), MCP server (`talos mcp`),
Markdown/FSAE report builder (`talos report`), and static demo exporter.
"""

from __future__ import annotations

import io
import json
import logging
from pathlib import Path
from typing import Any

import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq
import yaml
from pydantic import ValidationError

from talos_ci.pipeline.gates import evaluate_gates
from talos_ci.pipeline.schema import PipelineConfig, load_pipeline_config
from talos_ci.vcs import TalosRepository

logger = logging.getLogger(__name__)


def _read_snapshot_json(repo: TalosRepository, rev: str, rel_path: str) -> dict[str, Any] | None:
    try:
        raw = repo.read_snapshot_file(rev, rel_path)
    except RuntimeError:
        return None
    try:
        return json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return None


def _read_snapshot_pipeline_config(repo: TalosRepository, rev: str) -> PipelineConfig | None:
    try:
        raw = repo.read_snapshot_file(rev, "talos.yaml")
        data = yaml.safe_load(raw.decode("utf-8")) or {}
        return PipelineConfig.model_validate(data)
    except (RuntimeError, UnicodeDecodeError, yaml.YAMLError, ValidationError):
        cfg_path = repo.root / "talos.yaml"
        if cfg_path.is_file():
            try:
                return load_pipeline_config(cfg_path)
            except (OSError, yaml.YAMLError, ValidationError):
                return None
        return None


def _derivs_by_stage(derivs: list[dict[str, Any]]) -> dict[str, dict[str, Any]]:
    out: dict[str, dict[str, Any]] = {}
    for item in derivs:
        d = item.get("derivation", {})
        st = d.get("stage")
        if st:
            out[st] = item
    return out


def _metric_delta(
    base_metrics: dict[str, Any],
    head_metrics: dict[str, Any],
    key: str,
) -> dict[str, float | None] | None:
    bv = base_metrics.get(key)
    hv = head_metrics.get(key)
    if bv is None and hv is None:
        return None
    bf = float(bv) if isinstance(bv, (int, float)) and not isinstance(bv, bool) else None
    hf = float(hv) if isinstance(hv, (int, float)) and not isinstance(hv, bool) else None
    delta = round(hf - bf, 6) if (bf is not None and hf is not None) else None
    pct = (
        round(((hf - bf) / abs(bf)) * 100.0, 3)
        if (bf is not None and hf is not None and abs(bf) > 1e-12)
        else None
    )
    return {"base": bf, "head": hf, "delta": delta, "pct": pct}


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


def build_enriched_diff(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
    *,
    include_heatmap: bool = False,
    include_traces: bool = True,
    max_trace_points: int = 240,
) -> dict[str, Any]:
    """Build complete multi-domain engineering diff between `base_ref` and `head_ref`."""
    vcs_diff = repo.diff(base_ref, head_ref, include_heatmap=include_heatmap)
    base_snap_wrap = repo.get_snapshot(base_ref)
    head_snap_wrap = repo.get_snapshot(head_ref)
    base_derivs_list = repo.snapshot_derivations(base_ref)
    head_derivs_list = repo.snapshot_derivations(head_ref)

    base_by_stage = _derivs_by_stage(base_derivs_list)
    head_by_stage = _derivs_by_stage(head_derivs_list)

    # Identify STL mesh paths in base/head trees for interactive 3D viewport
    base_tree = repo.snapshot_tree(base_ref)
    head_tree = repo.snapshot_tree(head_ref)
    mesh_paths = sorted(
        {
            str(e["path"])
            for e in list(base_tree.get("entries", []))
            + list(head_tree.get("entries", []))
            if str(e.get("path", "")).lower().endswith(".stl")
        }
    )

    # Aero deltas (component wing + full car aero_map)
    base_aero_m = base_by_stage.get("aero", {}).get("derivation", {}).get("metrics", {})
    head_aero_m = head_by_stage.get("aero", {}).get("derivation", {}).get("metrics", {})
    base_map_m = base_by_stage.get("aero_map", {}).get("derivation", {}).get("metrics", {})
    head_map_m = head_by_stage.get("aero_map", {}).get("derivation", {}).get("metrics", {})

    aero_delta = {
        "wing": {
            "cl": _metric_delta(base_aero_m, head_aero_m, "cl"),
            "cd": _metric_delta(base_aero_m, head_aero_m, "cd"),
            "l_over_d": _metric_delta(base_aero_m, head_aero_m, "l_over_d"),
        },
        "full_car": {
            "cl": _metric_delta(base_map_m, head_map_m, "cl"),
            "cd": _metric_delta(base_map_m, head_map_m, "cd"),
            "l_over_d": _metric_delta(base_map_m, head_map_m, "l_over_d"),
            "front_balance_pct": _metric_delta(base_map_m, head_map_m, "front_balance_pct"),
            "rear_balance_pct": _metric_delta(base_map_m, head_map_m, "rear_balance_pct"),
        },
    }

    # Geometry legality check report (for 3D legality box wireframe + compliance badge)
    base_geom_check = _read_snapshot_json(repo, base_ref, "build/geometry_check.json")
    head_geom_check = _read_snapshot_json(repo, head_ref, "build/geometry_check.json")

    # Multi-circuit lap time + sector deltas
    base_laps = _read_snapshot_json(repo, base_ref, "build/lap_results.json") or {}
    head_laps = _read_snapshot_json(repo, head_ref, "build/lap_results.json") or {}
    base_circuits = base_laps.get("circuits", {})
    head_circuits = head_laps.get("circuits", {})

    all_circuit_names: list[str] = []
    for name in list(head_circuits.keys()) + list(base_circuits.keys()):
        if name not in all_circuit_names:
            all_circuit_names.append(name)

    circuits_diff: list[dict[str, Any]] = []
    for cname in all_circuit_names:
        bc = base_circuits.get(cname, {})
        hc = head_circuits.get(cname, {})
        b_lap = bc.get("lap_time_s")
        h_lap = hc.get("lap_time_s")
        d_lap = round(float(h_lap) - float(b_lap), 4) if (b_lap is not None and h_lap is not None) else None
        pct_lap = (
            round((d_lap / float(b_lap)) * 100.0, 3)
            if (d_lap is not None and b_lap is not None and abs(float(b_lap)) > 1e-9)
            else None
        )
        b_sec = bc.get("sector_times_s", [])
        h_sec = hc.get("sector_times_s", [])
        d_sec = [
            round(float(h_sec[i]) - float(b_sec[i]), 4)
            for i in range(min(len(b_sec), len(h_sec)))
        ]
        b_top = bc.get("top_speed_kmh")
        h_top = hc.get("top_speed_kmh")
        d_top = round(float(h_top) - float(b_top), 2) if (b_top is not None and h_top is not None) else None
        circuits_diff.append(
            {
                "circuit": cname,
                "category": hc.get("category") or bc.get("category") or "custom",
                "track_length_m": hc.get("track_length_m") or bc.get("track_length_m"),
                "base_lap_time_s": b_lap,
                "head_lap_time_s": h_lap,
                "delta_lap_time_s": d_lap,
                "delta_pct": pct_lap,
                "base_sectors_s": b_sec,
                "head_sectors_s": h_sec,
                "delta_sectors_s": d_sec,
                "base_top_speed_kmh": b_top,
                "head_top_speed_kmh": h_top,
                "delta_top_speed_kmh": d_top,
                "base_max_lat_g": bc.get("max_lat_g"),
                "head_max_lat_g": hc.get("max_lat_g"),
            }
        )

    weighted_lap_delta = _metric_delta(
        {"weighted_lap_time_s": base_laps.get("weighted_lap_time_s")},
        {"weighted_lap_time_s": head_laps.get("weighted_lap_time_s")},
        "weighted_lap_time_s",
    )

    # Distance-aligned telemetry traces from Parquet
    traces_diff: dict[str, list[dict[str, float]]] = {}
    if include_traces:
        base_traces = _load_parquet_traces_by_circuit(repo, base_ref)
        head_traces = _load_parquet_traces_by_circuit(repo, head_ref)
        for cname in all_circuit_names:
            aligned = _align_circuit_trace_diff(
                base_traces.get(cname), head_traces.get(cname), max_points=max_trace_points
            )
            if aligned:
                traces_diff[cname] = aligned

    # Re-evaluate head gates against base_ref (or configured compare_to) for clear scorecard
    gates_eval: list[dict[str, Any]] = []
    gate_summary = head_snap_wrap["snapshot"].get("gate_summary", {"passed": 0, "warned": 0, "failed": 0})
    cfg = _read_snapshot_pipeline_config(repo, head_ref)
    if cfg is not None and cfg.gates:
        head_stage_metrics = {
            st: item["derivation"].get("metrics", {}) for st, item in head_by_stage.items()
        }
        total_atr = sum(
            float(item["derivation"].get("compute", {}).get("atr_units", 0.0))
            for item in head_derivs_list
        )
        total_wall = sum(
            float(item["derivation"].get("compute", {}).get("wall_seconds", 0.0))
            for item in head_derivs_list
        )
        # Override compare_to with base_ref if a gate compares to a baseline branch
        adj_gates = []
        for g in cfg.gates:
            if g.compare_to is not None:
                adj_gates.append(g.model_copy(update={"compare_to": base_ref}))
            else:
                adj_gates.append(g)
        eval_res, eval_summary = evaluate_gates(
            repo=repo,
            gates=adj_gates,
            stage_metrics=head_stage_metrics,
            pipeline_compute={"atr_units": total_atr, "wall_seconds": total_wall},
            budgets=cfg.budgets,
        )
        gates_eval = [g.to_dict() for g in eval_res]
        gate_summary = eval_summary

    return {
        "base_rev": base_ref,
        "head_rev": head_ref,
        "base_snapshot": base_snap_wrap,
        "head_snapshot": head_snap_wrap,
        "mesh_paths": mesh_paths,
        "files": vcs_diff.get("files", []),
        "aero_delta": aero_delta,
        "geometry_check": {
            "base": base_geom_check,
            "head": head_geom_check,
        },
        "weighted_lap_time_s": weighted_lap_delta,
        "circuits": circuits_diff,
        "traces": traces_diff,
        "gates": gates_eval,
        "gate_summary": gate_summary,
        "derivations": {
            "base": base_derivs_list,
            "head": head_derivs_list,
        },
    }


def build_dag_view(repo: TalosRepository, rev: str = "HEAD") -> dict[str, Any]:
    """Build interactive DAG graph representation (nodes + edges) for a snapshot."""
    snap_wrap = repo.get_snapshot(rev)
    derivs = repo.snapshot_derivations(rev)
    by_stage = _derivs_by_stage(derivs)
    cfg = _read_snapshot_pipeline_config(repo, rev)

    nodes: list[dict[str, Any]] = []
    edges: list[dict[str, str]] = []

    if cfg is not None:
        order = cfg.topological_order()
        for rank, stage_name in enumerate(order):
            st_cfg = cfg.stages[stage_name]
            item = by_stage.get(stage_name)
            deriv = item["derivation"] if item else None
            nodes.append(
                {
                    "id": stage_name,
                    "rank": rank,
                    "worker": st_cfg.worker,
                    "derivation_id": item["id"] if item else None,
                    "derivation_key": deriv.get("derivation_key") if deriv else None,
                    "profile": deriv.get("profile") if deriv else None,
                    "solver": deriv.get("solver") if deriv else None,
                    "inputs": st_cfg.inputs,
                    "input_artifacts": deriv.get("inputs", {}) if deriv else {},
                    "outputs": st_cfg.outputs,
                    "output_artifacts": deriv.get("outputs", {}) if deriv else {},
                    "metrics": deriv.get("metrics", {}) if deriv else {},
                    "compute": deriv.get("compute", {}) if deriv else {},
                    "actor": deriv.get("actor") if deriv else None,
                    "created_at": deriv.get("created_at") if deriv else None,
                }
            )
            deps = set(st_cfg.depends_on)
            for in_label, src in st_cfg.inputs.items():
                if "." in src and "/" not in src and "#" not in src:
                    maybe_stage, maybe_out = src.split(".", 1)
                    if maybe_stage in cfg.stages and maybe_out in cfg.stages[maybe_stage].outputs:
                        deps.add(maybe_stage)
                        edges.append(
                            {
                                "from": maybe_stage,
                                "to": stage_name,
                                "label": f"{maybe_out} -> {in_label}",
                            }
                        )
            # Explicit depends_on not already captured by an output edge
            existing_from = {e["from"] for e in edges if e["to"] == stage_name}
            for d in sorted(deps - existing_from):
                edges.append({"from": d, "to": stage_name, "label": "depends_on"})
    else:
        for rank, item in enumerate(derivs):
            deriv = item["derivation"]
            nodes.append(
                {
                    "id": deriv.get("stage", f"stage-{rank}"),
                    "rank": rank,
                    "worker": deriv.get("solver", {}).get("name", "unknown"),
                    "derivation_id": item["id"],
                    "derivation_key": deriv.get("derivation_key"),
                    "profile": deriv.get("profile"),
                    "solver": deriv.get("solver"),
                    "inputs": {},
                    "input_artifacts": deriv.get("inputs", {}),
                    "outputs": {},
                    "output_artifacts": deriv.get("outputs", {}),
                    "metrics": deriv.get("metrics", {}),
                    "compute": deriv.get("compute", {}),
                    "actor": deriv.get("actor"),
                    "created_at": deriv.get("created_at"),
                }
            )

    return {
        "rev": rev,
        "snapshot": snap_wrap,
        "project": cfg.project.model_dump() if cfg else None,
        "nodes": nodes,
        "edges": edges,
    }


def build_audit_summary(
    repo: TalosRepository,
    *,
    limit: int = 100,
    actor_type: str | None = None,
) -> dict[str, Any]:
    """Aggregate ATR compute ledger, actor breakdown, and recent derivation receipts."""
    all_derivs = repo.list_all_derivations()
    cfg_path = repo.root / "talos.yaml"
    budgets = {
        "run_max_atr_units": 5.0,
        "agent_max_atr_units": 1.0,
        "monthly_atr_cap": 50.0,
    }
    if cfg_path.is_file():
        try:
            cfg = load_pipeline_config(cfg_path)
            budgets = cfg.budgets.model_dump()
        except (OSError, yaml.YAMLError, ValidationError) as exc:
            logger.debug("Skipping invalid talos.yaml while building audit summary: %s", exc)
    elif cfg := _read_snapshot_pipeline_config(repo, "HEAD"):
        budgets = cfg.budgets.model_dump()

    by_actor: dict[str, dict[str, Any]] = {
        "human": {"count": 0, "atr_units": 0.0, "wall_seconds": 0.0},
        "ci": {"count": 0, "atr_units": 0.0, "wall_seconds": 0.0},
        "agent": {"count": 0, "atr_units": 0.0, "wall_seconds": 0.0},
    }
    total_atr = 0.0
    total_wall = 0.0
    entries: list[dict[str, Any]] = []

    for item in all_derivs:
        d = item["derivation"]
        actor = d.get("actor", {})
        at = str(actor.get("type", "human")).lower()
        comp = d.get("compute", {})
        atr = float(comp.get("atr_units", 0.0))
        wall = float(comp.get("wall_seconds", 0.0))

        total_atr += atr
        total_wall += wall
        bucket = by_actor.setdefault(at, {"count": 0, "atr_units": 0.0, "wall_seconds": 0.0})
        bucket["count"] += 1
        bucket["atr_units"] = round(bucket["atr_units"] + atr, 6)
        bucket["wall_seconds"] = round(bucket["wall_seconds"] + wall, 4)

        if actor_type is None or at == actor_type.lower():
            entries.append(
                {
                    "derivation_id": item["id"],
                    "derivation_key": d.get("derivation_key"),
                    "stage": d.get("stage"),
                    "profile": d.get("profile"),
                    "solver": d.get("solver", {}).get("name"),
                    "solver_version": d.get("solver", {}).get("version"),
                    "actor_type": at,
                    "actor_id": actor.get("id", "unknown"),
                    "atr_units": round(atr, 6),
                    "wall_seconds": round(wall, 4),
                    "mesh_cells": int(comp.get("mesh_cells", 0)),
                    "created_at": d.get("created_at"),
                }
            )

    entries.sort(key=lambda e: str(e.get("created_at") or ""), reverse=True)
    monthly_cap = max(float(budgets.get("monthly_atr_cap", 50.0)), 1e-9)
    chain_verification = repo.audit_verify()

    return {
        "budgets": budgets,
        "chain_verification": chain_verification,
        "total_derivations": len(all_derivs),
        "total_atr_units": round(total_atr, 6),
        "total_wall_seconds": round(total_wall, 4),
        "monthly_utilization_pct": round((total_atr / monthly_cap) * 100.0, 2),
        "by_actor": by_actor,
        "entries": entries[: max(1, limit)],
    }


def explain_gate_failures(repo: TalosRepository, ref: str = "HEAD") -> dict[str, Any]:
    """Diagnose failing/warning gates on `ref` with metrics, legality box violations & solver state."""
    snap_wrap = repo.get_snapshot(ref)
    derivs = repo.snapshot_derivations(ref)
    by_stage = _derivs_by_stage(derivs)
    cfg = _read_snapshot_pipeline_config(repo, ref)

    if cfg is None:
        return {
            "ref": ref,
            "snapshot_id": snap_wrap["id"],
            "error": "No talos.yaml found for snapshot",
            "gates": [],
            "failing_gates": [],
            "warning_gates": [],
        }

    stage_metrics = {
        st: item["derivation"].get("metrics", {}) for st, item in by_stage.items()
    }
    total_atr = sum(
        float(item["derivation"].get("compute", {}).get("atr_units", 0.0)) for item in derivs
    )
    total_wall = sum(
        float(item["derivation"].get("compute", {}).get("wall_seconds", 0.0)) for item in derivs
    )

    gate_results, summary = evaluate_gates(
        repo=repo,
        gates=cfg.gates,
        stage_metrics=stage_metrics,
        pipeline_compute={"atr_units": total_atr, "wall_seconds": total_wall},
        budgets=cfg.budgets,
    )

    geom_check = _read_snapshot_json(repo, ref, "build/geometry_check.json") or {}
    lap_results = _read_snapshot_json(repo, ref, "build/lap_results.json") or {}

    failing: list[dict[str, Any]] = []
    warnings: list[dict[str, Any]] = []

    for g in gate_results:
        gd = g.to_dict()
        gd["stage_metrics"] = stage_metrics.get(g.stage, {})
        if g.compare_to is not None:
            try:
                base_derivs = _derivs_by_stage(repo.snapshot_derivations(g.compare_to))
                gd["baseline_metrics"] = (
                    base_derivs.get(g.stage, {}).get("derivation", {}).get("metrics", {})
                )
            except RuntimeError:
                gd["baseline_metrics"] = {}
        if g.status == "fail":
            failing.append(gd)
        elif g.status == "warn":
            warnings.append(gd)

    # Identify worst circuit regressions if any gate compares to a baseline
    circuit_regressions: list[dict[str, Any]] = []
    compare_refs = sorted({g.compare_to for g in cfg.gates if g.compare_to})
    if compare_refs:
        base_laps = _read_snapshot_json(repo, compare_refs[0], "build/lap_results.json") or {}
        b_circs = base_laps.get("circuits", {})
        h_circs = lap_results.get("circuits", {})
        for cname, hc in h_circs.items():
            bc = b_circs.get(cname)
            if bc and hc.get("lap_time_s") is not None and bc.get("lap_time_s") is not None:
                dt = round(float(hc["lap_time_s"]) - float(bc["lap_time_s"]), 4)
                if dt > 0.0:
                    b_sec = bc.get("sector_times_s", [])
                    h_sec = hc.get("sector_times_s", [])
                    sec_deltas = [
                        round(float(h_sec[i]) - float(b_sec[i]), 4)
                        for i in range(min(len(b_sec), len(h_sec)))
                    ]
                    circuit_regressions.append(
                        {
                            "circuit": cname,
                            "baseline_ref": compare_refs[0],
                            "delta_lap_time_s": dt,
                            "sector_deltas_s": sec_deltas,
                        }
                    )

    return {
        "ref": ref,
        "snapshot_id": snap_wrap["id"],
        "message": snap_wrap["snapshot"].get("message"),
        "regulation_profile": cfg.project.regulation_profile,
        "gate_summary": summary,
        "passed": summary["failed"] == 0,
        "gates": [g.to_dict() for g in gate_results],
        "failing_gates": failing,
        "warning_gates": warnings,
        "legality_violations": geom_check.get("violations", []),
        "aero_converged": stage_metrics.get("aero", {}).get("converged"),
        "circuit_regressions": circuit_regressions,
    }


def resolve_repo_root(path: Path) -> Path:
    return TalosRepository.open(path).root
