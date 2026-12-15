"""DAG topological scheduler and content-addressed `Derivation` memoization runner
(PLAN.md §2.2).
"""

from __future__ import annotations

import json
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import yaml

from talos_ci._native import blake3_hex
from talos_ci.pipeline.gates import GateEvalResult, evaluate_gates
from talos_ci.pipeline.schema import PipelineConfig, load_pipeline_config
from talos_ci.vcs import TalosRepository, derivation_key
from talos_ci.workers import (
    RunCancelledError,
    WorkerContext,
    WorkerRuntime,
    get_worker_digest,
    load_worker_fn,
)


@dataclass
class StageRunReport:
    stage: str
    worker: str
    derivation_id: str
    derivation_key: str
    cache_hit: bool
    wall_seconds: float
    atr_units: float
    metrics: dict[str, Any]
    outputs: dict[str, str]

    def to_dict(self) -> dict[str, Any]:
        return {
            "stage": self.stage,
            "worker": self.worker,
            "derivation_id": self.derivation_id,
            "derivation_key": self.derivation_key,
            "cache_hit": self.cache_hit,
            "wall_seconds": round(self.wall_seconds, 5),
            "atr_units": round(self.atr_units, 6),
            "metrics": self.metrics,
            "outputs": self.outputs,
        }


@dataclass
class PipelineRunReport:
    project: str
    profile: str
    regulation_profile: str
    stages: list[StageRunReport]
    gates: list[GateEvalResult]
    gate_summary: dict[str, int]
    total_wall_seconds: float
    total_atr_units: float
    cache_hits: int
    cache_misses: int
    snapshot_id: str | None = None

    @property
    def passed(self) -> bool:
        return self.gate_summary.get("failed", 0) == 0

    def to_dict(self) -> dict[str, Any]:
        return {
            "project": self.project,
            "profile": self.profile,
            "regulation_profile": self.regulation_profile,
            "passed": self.passed,
            "cache_hits": self.cache_hits,
            "cache_misses": self.cache_misses,
            "total_wall_seconds": round(self.total_wall_seconds, 5),
            "total_atr_units": round(self.total_atr_units, 6),
            "gate_summary": self.gate_summary,
            "snapshot_id": self.snapshot_id,
            "stages": [s.to_dict() for s in self.stages],
            "gates": [g.to_dict() for g in self.gates],
        }


MAX_DIR_INPUT_FILES = 5000
MAX_DIR_INPUT_BYTES = 2 * 1024 * 1024 * 1024
_DIR_JUNK_NAMES = {".ds_store", "thumbs.db", "desktop.ini"}


@dataclass
class ResolvedInput:
    path: Path
    artifact_id: str
    key_hash: str | None = None
    members: dict[str, str] = field(default_factory=dict)


def _is_dir_junk(rel_path: str) -> bool:
    parts = [p for p in rel_path.split("/") if p]
    if not parts:
        return True
    if any(p in {".talos", "__MACOSX"} for p in parts):
        return True
    last = parts[-1]
    return last.lower() in _DIR_JUNK_NAMES or last.startswith("._")


def _resolve_input_ref(
    repo: TalosRepository,
    config: PipelineConfig,
    src_ref: str,
    stage_outputs_artifacts: dict[str, dict[str, str]],
    stage_outputs_paths: dict[str, dict[str, Path]],
) -> ResolvedInput:
    """Resolve a stage input string into `ResolvedInput(path, artifact_id, key_hash, members)`.

    Supports:
    - Upstream stage output reference: `<stage>.<output_key>` (e.g. `geometry.mesh`)
    - Workspace file path: `params/wing.yaml`
    - Workspace file section selector: `params/vehicle.yaml#chassis_aero`
    - Workspace folder path (e.g. `cases/motorbike` or `cases/motorbike/`): ingests each member
      file and a canonical `talos.directory.v1` manifest for content-addressed caching & lineage.
    """
    if "." in src_ref and "/" not in src_ref and "#" not in src_ref:
        maybe_stage, maybe_out = src_ref.split(".", 1)
        if maybe_stage in config.stages and maybe_out in config.stages[maybe_stage].outputs:
            art_id = stage_outputs_artifacts[maybe_stage][maybe_out]
            out_path = stage_outputs_paths[maybe_stage][maybe_out]
            return ResolvedInput(path=out_path, artifact_id=art_id)

    section_path: str | None = None
    rel_file = src_ref
    if "#" in src_ref:
        rel_file, section_path = src_ref.split("#", 1)

    rel_clean = rel_file.rstrip("/") if rel_file not in {"", "."} else "."
    abs_path = (repo.root / rel_clean).resolve()
    if not abs_path.is_relative_to(repo.root.resolve()):
        raise ValueError(f"Pipeline input escapes repository: {src_ref!r}")
    if not abs_path.exists():
        raise FileNotFoundError(f"Pipeline input not found: {rel_file}")

    if abs_path.is_dir():
        if section_path:
            raise ValueError(f"Section selector '#{section_path}' is not valid for folder input '{rel_file}'.")
        entries: list[list[str]] = []
        members: dict[str, str] = {}
        total_bytes = 0
        for child in sorted(abs_path.rglob("*")):
            if child.is_symlink() or not child.is_file():
                continue
            rel_in_repo = child.relative_to(repo.root.resolve()).as_posix()
            if _is_dir_junk(rel_in_repo):
                continue
            rel_in_dir = child.relative_to(abs_path).as_posix()
            if len(entries) >= MAX_DIR_INPUT_FILES:
                raise ValueError(
                    f"Folder input '{rel_file}' exceeds maximum file limit ({MAX_DIR_INPUT_FILES})."
                )
            total_bytes += child.stat().st_size
            if total_bytes > MAX_DIR_INPUT_BYTES:
                raise ValueError(
                    f"Folder input '{rel_file}' exceeds maximum byte limit ({MAX_DIR_INPUT_BYTES})."
                )
            ing = repo.ingest_file(rel_in_repo)
            aid = ing["artifact_id"]
            entries.append([rel_in_dir, aid])
            members[rel_in_dir] = aid
        manifest_obj = {"type": "talos.directory.v1", "entries": entries}
        manifest_bytes = json.dumps(manifest_obj, sort_keys=True, separators=(",", ":")).encode("utf-8")
        manifest_name = (
            f"{rel_clean}/.talos-directory-manifest.json"
            if rel_clean != "."
            else ".talos-directory-manifest.json"
        )
        manifest_ing = repo.ingest_bytes(manifest_name, manifest_bytes)
        manifest_aid = manifest_ing["artifact_id"]
        return ResolvedInput(
            path=abs_path,
            artifact_id=manifest_aid,
            key_hash=manifest_aid,
            members=members,
        )

    ingested = repo.ingest_file(rel_clean)
    artifact_id = ingested["artifact_id"]

    if section_path:
        data = yaml.safe_load(abs_path.read_text()) or {}
        cur: Any = data
        for key in section_path.split("."):
            cur = cur.get(key, {}) if isinstance(cur, dict) else {}
        canonical = json.dumps(cur, sort_keys=True, separators=(",", ":")).encode("utf-8")
        section_hash = blake3_hex(canonical)
        return ResolvedInput(path=abs_path, artifact_id=artifact_id, key_hash=section_hash)

    return ResolvedInput(path=abs_path, artifact_id=artifact_id)


def run_pipeline(
    repo: TalosRepository,
    *,
    profile: str = "fast",
    config_path: Path | None = None,
    config: PipelineConfig | None = None,
    actor_type: str = "human",
    actor_id: str | None = None,
    commit_message: str | None = None,
    max_atr_units: float | None = None,
    stage_outputs_on_commit: bool = True,
    on_event: Callable[[str, dict[str, Any]], None] | None = None,
    cancel: threading.Event | None = None,
    runtime: WorkerRuntime | None = None,
) -> PipelineRunReport:
    """Execute the `talos.yaml` DAG with content-addressed `Derivation` memoization and gates."""
    t_pipeline_start = time.perf_counter()
    config_from_file = config is None
    if config is None:
        cfg_file = config_path or (repo.root / "talos.yaml")
        config = load_pipeline_config(cfg_file)

    cancel_event = cancel or (runtime.cancel if runtime is not None else None)
    if cancel_event is not None and cancel_event.is_set():
        raise RunCancelledError("Pipeline run was cancelled.")

    if config.profiles and profile not in config.profiles:
        raise ValueError(
            f"Unknown profile '{profile}'. Available: {sorted(config.profiles.keys())}"
        )

    order = config.topological_order()
    if on_event:
        on_event("log", {"message": f"Loaded {config.project.name}: {len(order)} stages ({profile})."})
    effective_atr_cap = max_atr_units
    if effective_atr_cap is None:
        effective_atr_cap = (
            config.budgets.agent_max_atr_units
            if actor_type == "agent"
            else config.budgets.run_max_atr_units
        )

    stage_reports: list[StageRunReport] = []
    stage_metrics: dict[str, dict[str, Any]] = {}
    stage_outputs_artifacts: dict[str, dict[str, str]] = {}
    stage_outputs_paths: dict[str, dict[str, Path]] = {}
    derivation_ids: list[str] = []
    all_output_rel_paths: list[str] = []

    total_atr_units = 0.0
    total_cpu_hours = 0.0
    total_mesh_cells = 0
    cache_hits = 0
    cache_misses = 0

    for stage_name in order:
        if cancel_event is not None and cancel_event.is_set():
            raise RunCancelledError(f"Pipeline run was cancelled before stage '{stage_name}'.")
        if on_event:
            on_event("stage_started", {"stage": stage_name})
        st_cfg = config.stages[stage_name]
        worker_name = str(config.resolve_profile_value(st_cfg.worker, profile))
        resolved_params = config.resolve_profile_value(st_cfg.params, profile)
        solver_digest = get_worker_digest(worker_name)

        # Resolve inputs & build deterministic cache key inputs
        input_paths: dict[str, Path] = {}
        input_artifact_ids: dict[str, str] = {}
        key_inputs: dict[str, str] = {}

        for in_name, src_ref in sorted(st_cfg.inputs.items()):
            resolved = _resolve_input_ref(
                repo, config, src_ref, stage_outputs_artifacts, stage_outputs_paths
            )
            input_paths[in_name] = resolved.path
            input_artifact_ids[in_name] = resolved.artifact_id
            for rel_member, member_aid in resolved.members.items():
                input_artifact_ids[f"{in_name}/{rel_member}"] = member_aid
            # When `#section` selector or directory manifest is used, key on key_hash!
            key_inputs[in_name] = resolved.key_hash if resolved.key_hash is not None else resolved.artifact_id

        # Include regulation_profile & custom regulations in geometry cache key so rulebook switches invalidate cleanly
        key_params = dict(resolved_params)
        if stage_name == "geometry":
            key_params["_regulation_profile"] = config.project.regulation_profile
            if config.project.regulations is not None:
                reg_dict = config.project.regulations.model_dump(exclude_none=True)
                key_params["_project_regulations"] = reg_dict
                resolved_params = {**resolved_params, "_project_regulations": reg_dict}

        dkey = derivation_key(stage_name, key_inputs, key_params, solver_digest)
        output_paths: dict[str, Path] = {
            out_name: (repo.root / rel_out).resolve()
            for out_name, rel_out in st_cfg.outputs.items()
        }

        t_stage_start = time.perf_counter()
        cached = repo.lookup_derivation(dkey)

        if cached is not None:
            # 100% CONTENT-ADDRESSED CACHE HIT (0 ms compute!)
            deriv_id = cached["id"]
            deriv_obj = cached["derivation"]
            out_artifacts: dict[str, str] = deriv_obj["outputs"]
            # Materialize cached output artifacts onto disk if missing or modified
            for out_name, rel_out in st_cfg.outputs.items():
                if out_name in out_artifacts:
                    repo.materialize_artifact(out_artifacts[out_name], rel_out)
                    all_output_rel_paths.append(rel_out)
            wall_s = time.perf_counter() - t_stage_start
            metrics = deriv_obj.get("metrics", {})
            cache_hits += 1
            atr_cost = 0.0
        else:
            # CACHE MISS -> lazily load worker, enforce budget cap, ingest outputs, store Derivation
            worker_fn = load_worker_fn(worker_name)
            t_stage_start = time.perf_counter()
            stage_runtime = (
                WorkerRuntime(
                    run_id=runtime.run_id,
                    log=runtime.log,
                    emit_telemetry=runtime.emit_telemetry,
                    cancel=cancel_event or runtime.cancel,
                    work_dir=runtime.work_dir,
                    docker_policy=runtime.docker_policy,
                    stage_name=stage_name,
                    executor=runtime.executor,
                    slurm_config=runtime.slurm_config,
                )
                if runtime is not None
                else (
                    WorkerRuntime(cancel=cancel_event, stage_name=stage_name)
                    if cancel_event is not None
                    else None
                )
            )
            ctx = WorkerContext(
                repo=repo,
                repo_root=repo.root,
                stage_name=stage_name,
                profile=profile,
                regulation_profile=config.project.regulation_profile,
                inputs=input_paths,
                input_artifact_ids=input_artifact_ids,
                outputs=output_paths,
                params=resolved_params,
                runtime=stage_runtime,
            )
            wres = worker_fn(ctx)
            if cancel_event is not None and cancel_event.is_set():
                raise RunCancelledError(f"Pipeline run was cancelled during stage '{stage_name}'.")
            wall_s = time.perf_counter() - t_stage_start

            out_artifacts = {}
            for out_name, rel_out in st_cfg.outputs.items():
                out_abs = output_paths[out_name]
                if not out_abs.exists():
                    raise RuntimeError(
                        f"Stage '{stage_name}' worker '{worker_name}' did not write output '{rel_out}'"
                    )
                ing = repo.ingest_file(rel_out)
                out_artifacts[out_name] = ing["artifact_id"]
                all_output_rel_paths.append(rel_out)

            atr_cost = float(wres.atr_units)
            total_atr_units += atr_cost
            cpu_h = wall_s / 3600.0
            total_cpu_hours += cpu_h
            total_mesh_cells = max(total_mesh_cells, int(wres.mesh_cells))

            deriv_payload = {
                "type": "derivation",
                "derivation_key": dkey,
                "stage": stage_name,
                "profile": profile,
                "inputs": input_artifact_ids,
                "params": key_params,
                "solver": {
                    "name": wres.solver_name,
                    "version": wres.solver_version,
                    "digest": wres.solver_digest,
                },
                "outputs": out_artifacts,
                "metrics": wres.metrics,
                "compute": {
                    "wall_seconds": round(wall_s, 6),
                    "cpu_core_hours": round(cpu_h, 8),
                    "peak_ram_mb": 0,
                    "mesh_cells": int(wres.mesh_cells),
                    "atr_units": round(atr_cost, 6),
                },
                "actor": {
                    "type": actor_type,
                    "id": actor_id or "engineer",
                },
                "created_at": datetime.now(UTC).isoformat().replace("+00:00", "Z"),
            }
            deriv_id = repo.record_derivation(deriv_payload)
            metrics = wres.metrics
            cache_misses += 1

        derivation_ids.append(deriv_id)
        stage_metrics[stage_name] = metrics
        stage_outputs_artifacts[stage_name] = out_artifacts
        stage_outputs_paths[stage_name] = output_paths

        stage_reports.append(
            StageRunReport(
                stage=stage_name,
                worker=worker_name,
                derivation_id=deriv_id,
                derivation_key=dkey,
                cache_hit=(cached is not None),
                wall_seconds=wall_s,
                atr_units=atr_cost,
                metrics=metrics,
                outputs=out_artifacts,
            )
        )
        if on_event:
            on_event("cache_hit" if cached is not None else "computed", stage_reports[-1].to_dict())
        if total_atr_units > effective_atr_cap + 1e-9:
            raise RuntimeError(
                f"ATR budget exceeded ({total_atr_units:.4f} > {effective_atr_cap:.4f} AU "
                f"for actor_type={actor_type})"
            )

    total_wall_s = time.perf_counter() - t_pipeline_start
    pipeline_compute = {
        "wall_seconds": round(total_wall_s, 6),
        "cpu_core_hours": round(total_cpu_hours, 8),
        "mesh_cells": total_mesh_cells,
        "atr_units": round(total_atr_units, 6),
        "cache_hits": cache_hits,
        "cache_misses": cache_misses,
    }

    gate_results, gate_summary = evaluate_gates(
        repo=repo,
        gates=config.gates,
        stage_metrics=stage_metrics,
        pipeline_compute=pipeline_compute,
        budgets=config.budgets,
    )
    if on_event:
        for gate in gate_results:
            on_event("gate_result", gate.to_dict())

    snapshot_id: str | None = None
    if commit_message is not None:
        if stage_outputs_on_commit:
            # Stage all pipeline config/inputs + outputs that exist in workspace
            to_stage: list[str] = ["talos.yaml"] if config_from_file and (repo.root / "talos.yaml").is_file() else []
            for st_cfg in config.stages.values():
                for src in st_cfg.inputs.values():
                    if "#" in src:
                        src = src.split("#", 1)[0]
                    src_clean = src.rstrip("/")
                    target = repo.root / src_clean
                    if target.is_file():
                        to_stage.append(src_clean)
            to_stage.extend(all_output_rel_paths)
            # Deduplicate preserving order
            seen: set[str] = set()
            unique_paths = [p for p in to_stage if not (p in seen or seen.add(p))]
            repo.add(unique_paths)
        snapshot_id = repo.commit(
            commit_message,
            author=actor_id,
            actor_type=actor_type,
            derivations=derivation_ids,
            gate_summary=gate_summary,
        )

    report = PipelineRunReport(
        project=config.project.name,
        profile=profile,
        regulation_profile=config.project.regulation_profile,
        stages=stage_reports,
        gates=gate_results,
        gate_summary=gate_summary,
        total_wall_seconds=total_wall_s,
        total_atr_units=total_atr_units,
        cache_hits=cache_hits,
        cache_misses=cache_misses,
        snapshot_id=snapshot_id,
    )
    if on_event:
        on_event("done", {"passed": report.passed, "snapshot_id": snapshot_id})
    return report
