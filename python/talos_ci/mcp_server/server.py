"""First-class TalosCI MCP Server (`talos mcp serve`, PLAN.md §2.6).

Exposes 9 engineering tools, 4 read-only resources, and 3 domain prompt templates over
standard MCP (`stdio` or `streamable-http`), with hard safety guardrails:
  - AI agents are strictly forbidden from committing directly onto protected branches (`main`).
  - AI agents cannot exceed `budgets.agent_max_atr_units` in `talos.yaml`.
  - Every agent derivation and snapshot is permanently attributed `actor_type="agent"`.
"""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any, Literal

import yaml
from mcp.server import MCPServer

from talos_ci.mcp_server.hosted import HostedMcpService
from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import load_pipeline_config
from talos_ci.protection import DEFAULT_PROTECTED_BRANCHES, check_branch_update
from talos_ci.report.analysis import (
    build_audit_summary,
    build_dag_view,
    build_enriched_diff,
    explain_gate_failures,
)
from talos_ci.report.builder import generate_review_report
from talos_ci.server.workspaces import (
    publish_derivation,
    publish_snapshot,
    repo_lock,
    safe_path,
    workspace,
    workspace_pipeline_config,
)
from talos_ci.vcs import TalosRepository

_SAFE_BRANCH_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,79}$")


def _apply_nested_override(data: dict[str, Any], dotted_key: str, value: Any) -> None:
    parts = [p for p in dotted_key.split(".") if p]
    if not parts:
        raise ValueError("Empty parameter key in override")
    cur: dict[str, Any] = data
    for key in parts[:-1]:
        nxt = cur.get(key)
        if not isinstance(nxt, dict):
            nxt = {}
            cur[key] = nxt
        cur = nxt
    cur[parts[-1]] = value


def _normalize_candidate_overrides(
    candidate: dict[str, Any],
) -> dict[str, dict[str, Any]]:
    """Normalize sweep override dicts into `{rel_yaml_path: {dotted_key: value}}`.

    Supports two intuitive LLM formats:
    1. File-grouped: `{"params/wing.yaml": {"flap.aoa_deg": 20.0}}`
    2. Hash-qualified flat keys: `{"params/wing.yaml#flap.aoa_deg": 20.0}`
    """
    grouped: dict[str, dict[str, Any]] = {}
    for k, v in candidate.items():
        if "#" in k:
            rel_file, dotted = k.split("#", 1)
            grouped.setdefault(rel_file.strip(), {})[dotted.strip()] = v
        elif isinstance(v, dict) and (k.endswith((".yaml", ".yml")) or "/" in k):
            target = grouped.setdefault(k.strip(), {})
            for sub_k, sub_v in v.items():
                if isinstance(sub_v, dict):
                    for leaf_k, leaf_v in sub_v.items():
                        target[f"{sub_k}.{leaf_k}"] = leaf_v
                else:
                    target[str(sub_k)] = sub_v
        else:
            # Default convenience target: `params/wing.yaml`
            grouped.setdefault("params/wing.yaml", {})[str(k)] = v
    return grouped


class TalosMcpService:
    """Core MCP tool/resource logic backed by a local Talos repository."""

    def __init__(
        self,
        repo_path: str | Path = ".",
        *,
        protected_branches: frozenset[str] = DEFAULT_PROTECTED_BRANCHES,
        agent_id: str = "talos-mcp-agent",
    ) -> None:
        self.repo_root = TalosRepository.open(repo_path).root
        self.protected_branches = frozenset(protected_branches)
        self.agent_id = agent_id

    def _open_repo(self) -> TalosRepository:
        return TalosRepository.open(self.repo_root)

    def _load_budgets(self, repo: TalosRepository) -> dict[str, float]:
        cfg_file = repo.root / "talos.yaml"
        if cfg_file.is_file():
            cfg = load_pipeline_config(cfg_file)
            return cfg.budgets.model_dump()
        return {
            "run_max_atr_units": 5.0,
            "agent_max_atr_units": 1.0,
            "monthly_atr_cap": 50.0,
        }

    def _run_in_workspace(
        self, repo: TalosRepository, scratch: TalosRepository, branch: str | None,
        parent: str | None, **options,
    ):
        workspace_pipeline_config(scratch.root)
        repo.record_run("agent", self.agent_id, parent, {
            "profile": options.get("profile", "fast"), "branch": branch,
        })

        def publish(kind: str, meta: dict[str, Any]) -> None:
            if kind == "computed":
                with repo_lock(repo):
                    publish_derivation(repo, scratch, meta["derivation_key"])

        report = run_pipeline(
            scratch, actor_type="agent", actor_id=self.agent_id, on_event=publish, **options
        )
        if branch and report.snapshot_id:
            publish_snapshot(repo, scratch, branch, parent, report.snapshot_id, self.agent_id)
        return report

    # ---- Tools (9) ----

    def repo_status(self) -> dict[str, Any]:
        repo = self._open_repo()
        st = repo.status()
        branches = repo.branches()
        cfg_info: dict[str, Any] | None = None
        cfg_file = repo.root / "talos.yaml"
        if cfg_file.is_file():
            cfg = load_pipeline_config(cfg_file)
            cfg_info = {
                "project": cfg.project.model_dump(),
                "budgets": cfg.budgets.model_dump(),
                "profiles": sorted(cfg.profiles.keys()),
                "stages": cfg.topological_order(),
            }
        return {
            "repo_root": str(repo.root),
            "protected_branches": sorted(self.protected_branches),
            "status": st,
            "branches": branches,
            "pipeline": cfg_info,
        }

    def list_snapshots(
        self,
        branch: str | None = None,
        limit: int = 20,
    ) -> list[dict[str, Any]]:
        repo = self._open_repo()
        return repo.log(rev=branch, limit=max(1, min(limit, 200)))

    def diff_snapshots(self, base_ref: str, head_ref: str) -> dict[str, Any]:
        repo = self._open_repo()
        return build_enriched_diff(
            repo,
            base_ref,
            head_ref,
            include_heatmap=False,
            include_traces=False,
        )

    def trace_lineage(self, ref: str, target: str) -> dict[str, Any]:
        repo = self._open_repo()
        tree = repo.snapshot_tree(ref)
        entry_map = {str(e["path"]): str(e["artifact_id"]) for e in tree.get("entries", [])}
        lookup = entry_map.get(target, target)
        rep = repo.lineage(lookup)
        rep["ref"] = ref
        rep["requested_target"] = target
        return rep

    def explain_gate_failure(self, ref: str = "HEAD") -> dict[str, Any]:
        repo = self._open_repo()
        return explain_gate_failures(repo, ref)

    def query_audit_ledger(
        self,
        limit: int = 50,
        actor_type: str | None = None,
    ) -> dict[str, Any]:
        repo = self._open_repo()
        return build_audit_summary(repo, limit=max(1, min(limit, 500)), actor_type=actor_type)

    def run_pipeline_guarded(
        self,
        *,
        profile: str = "fast",
        commit_message: str | None = None,
        max_atr_units: float | None = None,
    ) -> dict[str, Any]:
        repo = self._open_repo()
        st = repo.status()
        current_branch = st.get("branch")

        # Guardrail 1: Never allow AI agents to commit directly onto protected branches!
        if commit_message is not None:
            check_branch_update(current_branch, actor_type="agent", protected=self.protected_branches)

        # Guardrail 2: Strictly enforce `budgets.agent_max_atr_units` ceiling!
        budgets = self._load_budgets(repo)
        agent_cap = float(budgets.get("agent_max_atr_units", 1.0))
        if max_atr_units is not None:
            if max_atr_units <= 0.0:
                raise ValueError("max_atr_units must be positive")
            if max_atr_units > agent_cap + 1e-9:
                raise ValueError(
                    f"Budget guardrail: requested max_atr_units={max_atr_units:.4f} exceeds "
                    f"talos.yaml budgets.agent_max_atr_units={agent_cap:.4f}."
                )
            effective_cap = float(max_atr_units)
        else:
            effective_cap = agent_cap

        if commit_message is not None and not current_branch:
            raise ValueError("Select a branch before committing a run.")
        parent = st.get("head_snapshot")
        branch = current_branch if commit_message is not None else None
        with workspace(repo, parent, branch=branch, working=True) as scratch:
            report = self._run_in_workspace(
                repo, scratch, branch, parent, profile=profile, commit_message=commit_message,
                max_atr_units=effective_cap,
            )
            return report.to_dict()

    def propose_sweep(
        self,
        *,
        base_ref: str,
        branch_prefix: str,
        param_overrides_list: list[dict[str, Any]],
        profile: str = "fast",
        max_atr_units: float | None = None,
    ) -> dict[str, Any]:
        """Run a multi-candidate autonomous design sweep on isolated branches (never mutates `main`)."""
        if not param_overrides_list:
            raise ValueError("param_overrides_list must contain at least one candidate override dict")
        if len(param_overrides_list) > 25:
            raise ValueError("Sweep capped at 25 candidates per invocation for compute safety")

        prefix = branch_prefix.strip().rstrip("/")
        if not prefix or not _SAFE_BRANCH_RE.match(prefix):
            raise ValueError(f"Invalid branch_prefix '{branch_prefix}'")
        if prefix in self.protected_branches:
            raise ValueError(
                f"Branch protection: branch_prefix '{prefix}' cannot match a protected branch"
            )

        repo = self._open_repo()
        budgets = self._load_budgets(repo)
        agent_cap = float(budgets.get("agent_max_atr_units", 1.0))
        sweep_cap = agent_cap if max_atr_units is None else min(float(max_atr_units), agent_cap)
        if max_atr_units is not None and max_atr_units > agent_cap + 1e-9:
            raise ValueError(
                f"Budget guardrail: sweep max_atr_units={max_atr_units:.4f} exceeds "
                f"budgets.agent_max_atr_units={agent_cap:.4f}."
            )

        orig_status = repo.status()
        orig_branch = orig_status.get("branch") or orig_status.get("head_snapshot")
        if orig_status.get("staged") or orig_status.get("modified") or orig_status.get("conflicts"):
            raise ValueError(
                "Workspace has uncommitted changes or conflicts. Commit or clean before running a sweep."
            )

        base_snap = repo.get_snapshot(base_ref)
        base_derivs = {
            d["derivation"]["stage"]: d["derivation"].get("metrics", {})
            for d in repo.snapshot_derivations(base_ref)
        }
        base_weighted_lap = base_derivs.get("lap_sim", {}).get("weighted_lap_time_s")

        existing_branches = {b["name"] for b in repo.branches()}
        candidates_out: list[dict[str, Any]] = []
        spent_atr = 0.0

        parent = base_snap["id"]
        for idx, raw_overrides in enumerate(param_overrides_list, start=1):
            remaining_atr = round(sweep_cap - spent_atr, 6)
            if remaining_atr <= 1e-6:
                raise RuntimeError(
                    f"Sweep halted at candidate {idx}: cumulative ATR budget "
                    f"({sweep_cap:.4f} AU) exhausted."
                )

            branch_name = f"{prefix}-{idx:02d}"
            suffix_n = 1
            while branch_name in existing_branches or branch_name in self.protected_branches:
                branch_name = f"{prefix}-{idx:02d}-r{suffix_n}"
                suffix_n += 1
            existing_branches.add(branch_name)
            repo.branch_create(branch_name, start_rev=parent)
            grouped = _normalize_candidate_overrides(raw_overrides)
            with workspace(repo, parent, branch=branch_name) as scratch:
                applied_summary: list[str] = []
                for rel_file, kv_map in sorted(grouped.items()):
                    target_path = safe_path(scratch.root, rel_file)
                    if not target_path.is_file():
                        raise FileNotFoundError(f"Sweep target parameter file not found: '{rel_file}'")
                    doc = yaml.safe_load(target_path.read_text()) or {}
                    for dotted_key, new_val in sorted(kv_map.items()):
                        _apply_nested_override(doc, dotted_key, new_val)
                        applied_summary.append(f"{rel_file}#{dotted_key}={new_val}")
                    target_path.write_text(yaml.safe_dump(doc, sort_keys=False))

                msg = f"agent sweep [{branch_name}]: " + ", ".join(applied_summary[:4])
                report = self._run_in_workspace(
                    repo, scratch, branch_name, parent, profile=profile, commit_message=msg,
                    max_atr_units=remaining_atr,
                )
            spent_atr = round(spent_atr + report.total_atr_units, 6)

            st_map = {s.stage: s.metrics for s in report.stages}
            lap_m = st_map.get("lap_sim", {})
            aero_map_m = st_map.get("aero_map", {})
            w_lap = lap_m.get("weighted_lap_time_s")
            delta_w = (
                round(float(w_lap) - float(base_weighted_lap), 4)
                if (w_lap is not None and base_weighted_lap is not None)
                else None
            )
            per_circuit = {
                k[: -len("_lap_time_s")]: v
                for k, v in lap_m.items()
                if k.endswith("_lap_time_s") and k != "weighted_lap_time_s"
            }

            candidates_out.append(
                {
                    "candidate_index": idx,
                    "branch": branch_name,
                    "snapshot_id": report.snapshot_id,
                    "overrides": grouped,
                    "passed": report.passed,
                    "gate_summary": report.gate_summary,
                    "weighted_lap_time_s": w_lap,
                    "delta_weighted_lap_time_s": delta_w,
                    "circuit_lap_times_s": per_circuit,
                    "cl": aero_map_m.get("cl"),
                    "cd": aero_map_m.get("cd"),
                    "l_over_d": aero_map_m.get("l_over_d"),
                    "front_balance_pct": aero_map_m.get("front_balance_pct"),
                    "atr_units": round(report.total_atr_units, 6),
                    "cache_hits": report.cache_hits,
                }
            )

        # Rank passing candidates first, then fastest weighted lap time
        ranked = sorted(
            candidates_out,
            key=lambda c: (
                0 if c["passed"] else 1,
                c["weighted_lap_time_s"] if c["weighted_lap_time_s"] is not None else 1e9,
            ),
        )

        # Identify non-dominated Pareto candidates (minimize weighted_lap_time_s, maximize l_over_d)
        pareto_branches: list[str] = []
        for c in ranked:
            if c["weighted_lap_time_s"] is None or c["l_over_d"] is None:
                continue
            dominated = any(
                (
                    o["branch"] != c["branch"]
                    and o["weighted_lap_time_s"] is not None
                    and o["l_over_d"] is not None
                    and o["weighted_lap_time_s"] <= c["weighted_lap_time_s"]
                    and o["l_over_d"] >= c["l_over_d"]
                    and (
                        o["weighted_lap_time_s"] < c["weighted_lap_time_s"]
                        or o["l_over_d"] > c["l_over_d"]
                    )
                )
                for o in ranked
            )
            if not dominated:
                pareto_branches.append(c["branch"])

        return {
            "base_ref": base_ref,
            "base_snapshot_id": base_snap["id"],
            "base_weighted_lap_time_s": base_weighted_lap,
            "profile": profile,
            "total_atr_units": spent_atr,
            "atr_budget_cap": sweep_cap,
            "restored_ref": orig_branch,
            "pareto_branches": pareto_branches,
            "candidates": ranked,
        }

    def generate_report(
        self,
        base_ref: str,
        head_ref: str,
        format: Literal["markdown", "fsae_design"] = "markdown",
    ) -> str:
        repo = self._open_repo()
        return generate_review_report(repo, base_ref, head_ref, format=format)

    # ---- Resources (4) ----

    def resource_repo_status(self) -> str:
        return json.dumps(self.repo_status(), indent=2)

    def resource_dag_current(self) -> str:
        repo = self._open_repo()
        return json.dumps(build_dag_view(repo, "HEAD"), indent=2)

    def resource_audit_budget(self) -> str:
        return json.dumps(self.query_audit_ledger(limit=100), indent=2)

    def resource_snapshot_summary(self, snapshot_id: str) -> str:
        repo = self._open_repo()
        snap = repo.get_snapshot(snapshot_id)
        derivs = repo.snapshot_derivations(snapshot_id)
        return json.dumps(
            {
                "snapshot": snap,
                "derivations": derivs,
            },
            indent=2,
        )


def create_mcp_server(
    repo_path: str | Path = ".",
    *,
    protected_branches: frozenset[str] = DEFAULT_PROTECTED_BRANCHES,
    host: str = "127.0.0.1",
    port: int = 8765,
    server_repo: str | None = None,
    server_ref: str = "HEAD",
) -> MCPServer:
    """Construct the official `MCPServer` instance with all 9 tools, 4 resources & 3 prompts."""
    service = (
        HostedMcpService(server_repo, server_ref)
        if server_repo else TalosMcpService(repo_path, protected_branches=protected_branches)
    )
    mcp = MCPServer(
        name="talos-ci",
        version="0.1.0",
        instructions=(
            "TalosCI Engineering VCS & Simulation CI/CD server. "
            "Use `talos_diff_snapshots`, `talos_explain_gate_failure`, and `talos_propose_sweep` "
            "to diagnose aerodynamic/lap-time regressions and explore setups on isolated branches. "
            "Never attempt to commit directly to protected branches like `main`."
        ),
    )
    # Stash service reference for introspection / tests and store host/port defaults
    mcp._talos_service = service  # type: ignore[attr-defined]
    mcp._talos_http_host = host  # type: ignore[attr-defined]
    mcp._talos_http_port = port  # type: ignore[attr-defined]

    # ---- 9 Tools ----

    @mcp.tool(
        name="talos_repo_status",
        description="Inspect current branch, HEAD snapshot, modified/lazy files, CAD locks, and talos.yaml budgets.",
    )
    def talos_repo_status() -> dict[str, Any]:
        return service.repo_status()

    @mcp.tool(
        name="talos_list_snapshots",
        description="List snapshots in the Talos DAG with actor attribution, tags, gate summary, and derivation counts.",
    )
    def talos_list_snapshots(
        branch: str | None = None,
        limit: int = 20,
    ) -> list[dict[str, Any]]:
        return service.list_snapshots(branch=branch, limit=limit)

    @mcp.tool(
        name="talos_diff_snapshots",
        description="Compute semantic YAML % diff, Rust 3D STL geometry diff (Hausdorff + cell reuse), aero balance deltas, and multi-circuit lap/sector deltas.",
    )
    def talos_diff_snapshots(base_ref: str, head_ref: str) -> dict[str, Any]:
        return service.diff_snapshots(base_ref, head_ref)

    @mcp.tool(
        name="talos_trace_lineage",
        description="Trace full upstream and downstream Derivation provenance for a target artifact path or BLAKE3 hash at `ref`.",
    )
    def talos_trace_lineage(ref: str, target: str) -> dict[str, Any]:
        return service.trace_lineage(ref, target)

    @mcp.tool(
        name="talos_explain_gate_failure",
        description="Diagnose failing or warning regression gates on `ref`, returning expressions, actual vs baseline values, legality box violations, and regressed circuits/sectors.",
    )
    def talos_explain_gate_failure(ref: str = "HEAD") -> dict[str, Any]:
        return service.explain_gate_failure(ref)

    @mcp.tool(
        name="talos_query_audit_ledger",
        description="Query the ATR compute budget ledger with human/CI/agent attribution and derivation compute receipts.",
    )
    def talos_query_audit_ledger(
        limit: int = 50,
        actor_type: str | None = None,
    ) -> dict[str, Any]:
        return service.query_audit_ledger(limit=limit, actor_type=actor_type)

    @mcp.tool(
        name="talos_run_pipeline",
        description=(
            "Execute the talos.yaml simulation DAG as an attributed AI agent. "
            "Strictly enforces budgets.agent_max_atr_units and blocks direct commits onto protected branches like main."
        ),
    )
    def talos_run_pipeline(
        profile: str = "fast",
        commit_message: str | None = None,
        max_atr_units: float | None = None,
    ) -> dict[str, Any]:
        return service.run_pipeline_guarded(
            profile=profile,
            commit_message=commit_message,
            max_atr_units=max_atr_units,
        )

    @mcp.tool(
        name="talos_propose_sweep",
        description=(
            "Run a bounded multi-candidate parameter sweep on isolated branches branched from `base_ref` "
            "(never mutates `main`), commit agent-attributed snapshots, and return a ranked Pareto table."
        ),
    )
    def talos_propose_sweep(
        base_ref: str,
        branch_prefix: str,
        param_overrides_list: list[dict[str, Any]],
        profile: str = "fast",
        max_atr_units: float | None = None,
    ) -> dict[str, Any]:
        return service.propose_sweep(
            base_ref=base_ref,
            branch_prefix=branch_prefix,
            param_overrides_list=param_overrides_list,
            profile=profile,
            max_atr_units=max_atr_units,
        )

    @mcp.tool(
        name="talos_generate_report",
        description="Generate a structured Markdown engineering PR review or Formula Student Design Event justification report.",
    )
    def talos_generate_report(
        base_ref: str,
        head_ref: str,
        format: Literal["markdown", "fsae_design"] = "markdown",
    ) -> str:
        return service.generate_report(base_ref, head_ref, format=format)

    # ---- 4 Resources ----

    @mcp.resource(
        "talos://repo/status",
        name="repo_status",
        description="Current Talos repository branch, HEAD, locks, and pipeline budgets.",
        mime_type="application/json",
    )
    def res_repo_status() -> str:
        return service.resource_repo_status()

    @mcp.resource(
        "talos://dag/current",
        name="dag_current",
        description="Current HEAD simulation DAG nodes, edges, derivations, and solver digests.",
        mime_type="application/json",
    )
    def res_dag_current() -> str:
        return service.resource_dag_current()

    @mcp.resource(
        "talos://audit/budget",
        name="audit_budget",
        description="ATR compute budget utilization and human/CI/agent attribution ledger.",
        mime_type="application/json",
    )
    def res_audit_budget() -> str:
        return service.resource_audit_budget()

    @mcp.resource(
        "talos://snapshots/{snapshot_id}/summary",
        name="snapshot_summary",
        description="Full snapshot metadata and attached derivation receipts for a snapshot or ref.",
        mime_type="application/json",
    )
    def res_snapshot_summary(snapshot_id: str) -> str:
        return service.resource_snapshot_summary(snapshot_id)

    # ---- 3 Prompts ----

    @mcp.prompt(
        name="diagnose_lap_regression",
        description="Structured physics diagnosis workflow for a lap-time regression on a specific circuit.",
    )
    def prompt_diagnose_lap_regression(
        base_ref: str,
        head_ref: str,
        circuit: str,
    ) -> str:
        return (
            f"Diagnose the lap-time change between `{base_ref}` and `{head_ref}` on circuit `{circuit}`:\n"
            f"1. Call `talos_diff_snapshots(base_ref='{base_ref}', head_ref='{head_ref}')` and inspect "
            f"YAML parameter deltas, 3D STL Hausdorff max deviation, ΔCL/ΔCD/ΔL/D, front balance shift, "
            f"and `{circuit}` sector deltas (S1/S2/S3) + top speed delta.\n"
            f"2. Call `talos_explain_gate_failure(ref='{head_ref}')` to check legality or balance gates.\n"
            f"3. Separate straight-line drag losses from cornering downforce/balance effects, and propose "
            f"2-3 targeted parameter adjustments to test via `talos_propose_sweep`."
        )

    @mcp.prompt(
        name="review_aero_branch",
        description="Complete aerodynamic engineering pull-request review checklist comparing two branches.",
    )
    def prompt_review_aero_branch(base_ref: str, head_ref: str) -> str:
        return (
            f"Perform a rigorous motorsport aerodynamic PR review comparing `{base_ref}` → `{head_ref}`:\n"
            f"1. Call `talos_diff_snapshots(base_ref='{base_ref}', head_ref='{head_ref}')`.\n"
            f"2. Verify geometry watertightness, FIA/FSAE legality box compliance, and 3D Hausdorff max deviation.\n"
            f"3. Quantify wing & full-car ΔCL, ΔCD, ΔL/D, and aerodynamic front balance shift (%).\n"
            f"4. Evaluate multi-circuit lap-time trade-offs (high-speed vs high-downforce tracks).\n"
            f"5. Call `talos_generate_report(base_ref='{base_ref}', head_ref='{head_ref}', format='markdown')` "
            f"and provide a clear MERGE / REVISE recommendation."
        )

    @mcp.prompt(
        name="prepare_fsae_design_defense",
        description="Build a Formula Student / FSAE Design Event judge-ready engineering defense brief.",
    )
    def prompt_prepare_fsae_design_defense(base_ref: str, head_ref: str) -> str:
        return (
            f"Prepare a Formula Student / FSAE Design Event defense justifying `{head_ref}` over `{base_ref}`:\n"
            f"1. Call `talos_generate_report(base_ref='{base_ref}', head_ref='{head_ref}', format='fsae_design')`.\n"
            f"2. Call `talos_trace_lineage(ref='{head_ref}', target='build/lap_results.json')` to cite exact "
            f"cryptographic derivation hashes connecting wing CAD parameters → aero polars → dynamic event lap times.\n"
            f"3. Highlight rulebook legality box margin, Skidpad/Autocross/Accel trade-offs, and manufacturing "
            f"validation tolerances based on the 3D Hausdorff deviation metrics."
        )

    return mcp
