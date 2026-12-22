"""First-class TalosCI MCP Server (`talos mcp serve`, PLAN.md §2.6).

Exposes 9 engineering tools, 4 read-only resources, and prompts for the installed plugins over
standard MCP (`stdio` or `streamable-http`), with hard safety guardrails:
  - AI agents are strictly forbidden from committing directly onto protected branches (`main`).
  - AI agents cannot exceed `budgets.agent_max_atr_units` in `talos.yaml`.
  - Every agent derivation and snapshot is permanently attributed `actor_type="agent"`.
"""

from __future__ import annotations

from pathlib import Path
from typing import Any

from mcp.server import MCPServer

from talos_ci import __version__
from talos_ci.mcp_server.hosted import HostedMcpService
from talos_ci.plugins import load_plugins
from talos_ci.protection import DEFAULT_PROTECTED_BRANCHES

from .service import TalosMcpService, _apply_nested_override, _normalize_candidate_overrides  # noqa: F401


def create_mcp_server(
    repo_path: str | Path = ".",
    *,
    protected_branches: frozenset[str] = DEFAULT_PROTECTED_BRANCHES,
    host: str = "127.0.0.1",
    port: int = 8765,
    server_repo: str | None = None,
    server_ref: str = "HEAD",
) -> MCPServer:
    """Construct the `MCPServer` with its tools, resources and the prompts installed plugins support."""
    service = (
        HostedMcpService(server_repo, server_ref)
        if server_repo else TalosMcpService(repo_path, protected_branches=protected_branches)
    )
    mcp = MCPServer(
        name="talos-ci",
        version=__version__,
        instructions=(
            "TalosCI Engineering VCS & Simulation CI/CD server. "
            "Use `talos_diff_snapshots`, `talos_explain_gate_failure`, and `talos_propose_sweep` "
            "to diagnose engineering regressions and explore setups on isolated branches. "
            "Never attempt to commit directly to protected branches like `main`."
        ),
    )
    mcp._talos_service = service  # type: ignore[attr-defined]
    mcp._talos_http_host = host  # type: ignore[attr-defined]
    mcp._talos_http_port = port  # type: ignore[attr-defined]
    domains = {"lapsim", "motorsport"} if server_repo else {plugin.id for plugin in load_plugins()}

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
        description="Compute semantic YAML % diff, Rust 3D STL geometry diff (Hausdorff + cell reuse), gate results, and the aero, legality and lap deltas supplied by installed plugins.",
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
        description="Diagnose failing or warning regression gates on `ref`, returning expressions, actual vs baseline values, and any legality violations or regressed circuits reported by plugins.",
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
        description="Generate a structured Markdown engineering PR review (`markdown`) or a report format added by a plugin, such as `fsae_design`.",
    )
    def talos_generate_report(
        base_ref: str,
        head_ref: str,
        format: str = "markdown",
    ) -> str:
        return service.generate_report(base_ref, head_ref, format=format)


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


    if "lapsim" in domains:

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

    if "motorsport" in domains:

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
