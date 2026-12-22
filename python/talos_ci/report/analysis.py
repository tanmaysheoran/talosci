"""Shared engineering diff, DAG, gate, and audit analysis helpers.

Used consistently by the FastAPI server (`talos ui`), MCP server (`talos mcp`),
Markdown/FSAE report builder (`talos report`), and static demo exporter.
"""

from __future__ import annotations

import json
import logging
from pathlib import Path
from typing import Any

import yaml
from pydantic import ValidationError

from talos_ci.pipeline.gates import evaluate_gates
from talos_ci.pipeline.schema import (
    PipelineConfig,
    load_pipeline_config,
    load_snapshot_pipeline_config,
)
from talos_ci.plugins import PluginError, enrich_diff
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
    return load_snapshot_pipeline_config(repo, rev, fallback_disk=True)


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


def _domain_fields() -> dict[str, Any]:
    return {
        "aero_delta": {
            "wing": dict.fromkeys(("cl", "cd", "l_over_d")),
            "full_car": dict.fromkeys(
                ("cl", "cd", "l_over_d", "front_balance_pct", "rear_balance_pct")
            ),
        },
        "geometry_check": {"base": None, "head": None},
        "weighted_lap_time_s": None,
        "circuits": [],
        "traces": {},
    }


def _evaluate_snapshot_gates(
    repo: TalosRepository,
    derivs: list[dict[str, Any]],
    by_stage: dict[str, dict[str, Any]],
    cfg: PipelineConfig,
    *,
    compare_override: str | None = None,
):
    stage_metrics = {
        st: item["derivation"].get("metrics", {}) for st, item in by_stage.items()
    }
    total_atr = sum(
        float(item["derivation"].get("compute", {}).get("atr_units", 0.0)) for item in derivs
    )
    total_wall = sum(
        float(item["derivation"].get("compute", {}).get("wall_seconds", 0.0)) for item in derivs
    )
    gates = (
        [
            g.model_copy(update={"compare_to": compare_override}) if g.compare_to is not None else g
            for g in cfg.gates
        ]
        if compare_override is not None
        else cfg.gates
    )
    eval_res, eval_summary = evaluate_gates(
        repo=repo,
        gates=gates,
        stage_metrics=stage_metrics,
        pipeline_compute={"atr_units": total_atr, "wall_seconds": total_wall},
        budgets=cfg.budgets,
    )
    return stage_metrics, eval_res, eval_summary


def _dag_node(
    stage_id: str,
    rank: int,
    worker: str,
    item: dict[str, Any] | None,
    *,
    inputs: dict[str, Any] | None = None,
    outputs: dict[str, Any] | None = None,
) -> dict[str, Any]:
    deriv = item["derivation"] if item else None
    return {
        "id": stage_id,
        "rank": rank,
        "worker": worker,
        "derivation_id": item["id"] if item else None,
        "derivation_key": deriv.get("derivation_key") if deriv else None,
        "profile": deriv.get("profile") if deriv else None,
        "solver": deriv.get("solver") if deriv else None,
        "inputs": inputs or {},
        "input_artifacts": deriv.get("inputs", {}) if deriv else {},
        "outputs": outputs or {},
        "output_artifacts": deriv.get("outputs", {}) if deriv else {},
        "metrics": deriv.get("metrics", {}) if deriv else {},
        "compute": deriv.get("compute", {}) if deriv else {},
        "actor": deriv.get("actor") if deriv else None,
        "created_at": deriv.get("created_at") if deriv else None,
    }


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

    head_by_stage = _derivs_by_stage(head_derivs_list)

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

    gates_eval: list[dict[str, Any]] = []
    gate_summary = head_snap_wrap["snapshot"].get("gate_summary", {"passed": 0, "warned": 0, "failed": 0})
    cfg = _read_snapshot_pipeline_config(repo, head_ref)
    if cfg is not None and cfg.gates:
        _, eval_res, gate_summary = _evaluate_snapshot_gates(
            repo, head_derivs_list, head_by_stage, cfg, compare_override=base_ref
        )
        gates_eval = [g.to_dict() for g in eval_res]

    core = {
        "base_rev": base_ref,
        "head_rev": head_ref,
        "base_snapshot": base_snap_wrap,
        "head_snapshot": head_snap_wrap,
        "mesh_paths": mesh_paths,
        "files": vcs_diff.get("files", []),
        "gates": gates_eval,
        "gate_summary": gate_summary,
        "derivations": {
            "base": base_derivs_list,
            "head": head_derivs_list,
        },
    }
    enriched = enrich_diff(
        repo,
        base_ref,
        head_ref,
        include_traces=include_traces,
        max_trace_points=max_trace_points,
    )
    if reserved := sorted(core.keys() & enriched.keys()):
        raise PluginError(f"Plugins cannot replace engineering diff fields {reserved}.")
    return {**core, **_domain_fields(), **enriched}


def build_dag_view(repo: TalosRepository, rev: str = "HEAD") -> dict[str, Any]:
    """Build interactive DAG graph representation (nodes + edges) for a snapshot."""
    snap_wrap = repo.get_snapshot(rev)
    derivs = repo.snapshot_derivations(rev)
    by_stage = _derivs_by_stage(derivs)
    cfg = _read_snapshot_pipeline_config(repo, rev)

    nodes: list[dict[str, Any]] = []
    edges: list[dict[str, str]] = []

    if cfg is not None:
        for rank, stage_name in enumerate(cfg.topological_order()):
            st_cfg = cfg.stages[stage_name]
            nodes.append(
                _dag_node(
                    stage_name,
                    rank,
                    st_cfg.worker,
                    by_stage.get(stage_name),
                    inputs=st_cfg.inputs,
                    outputs=st_cfg.outputs,
                )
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
            existing_from = {e["from"] for e in edges if e["to"] == stage_name}
            for d in sorted(deps - existing_from):
                edges.append({"from": d, "to": stage_name, "label": "depends_on"})
    else:
        for rank, item in enumerate(derivs):
            deriv = item["derivation"]
            nodes.append(
                _dag_node(
                    deriv.get("stage", f"stage-{rank}"),
                    rank,
                    deriv.get("solver", {}).get("name", "unknown"),
                    item,
                )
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

    stage_metrics, gate_results, summary = _evaluate_snapshot_gates(repo, derivs, by_stage, cfg)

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

    baseline_ref = min((g.compare_to for g in cfg.gates if g.compare_to), default=ref)
    try:
        repo.get_snapshot(baseline_ref)
    except RuntimeError:
        baseline_ref = ref
    domain = {
        **_domain_fields(),
        **enrich_diff(repo, baseline_ref, ref, include_traces=False),
    }
    circuit_regressions = [
        {
            "circuit": row["circuit"],
            "baseline_ref": baseline_ref,
            "delta_lap_time_s": row["delta_lap_time_s"],
            "sector_deltas_s": row["delta_sectors_s"],
        }
        for row in domain["circuits"]
        if row["delta_lap_time_s"] is not None and row["delta_lap_time_s"] > 0.0
    ]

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
        "legality_violations": (domain["geometry_check"]["head"] or {}).get("violations", []),
        "aero_converged": stage_metrics.get("aero", {}).get("converged"),
        "circuit_regressions": circuit_regressions,
    }


def resolve_repo_root(path: Path) -> Path:
    return TalosRepository.open(path).root
