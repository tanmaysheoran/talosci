"""Integration tests for the first-class TalosCI MCP Server (PLAN.md §2.6).

Verifies all 9 tools, 4 resources, 3 prompts, protected-branch commit blocking,
agent ATR budget caps, autonomous multi-branch sweep & Pareto ranking, and gate diagnosis.
"""

from __future__ import annotations

import asyncio
import json
import shutil
from pathlib import Path

import pytest
import yaml
from talos_ci import TalosRepository, run_pipeline
from talos_ci.mcp_server import TalosMcpService, create_mcp_server

EXAMPLES_DIR = Path(__file__).resolve().parents[2] / "assets" / "examples"


def _seed_fsae_repo(tmp_path: Path) -> TalosRepository:
    src = EXAMPLES_DIR / "fsae-rear-wing"
    repo = TalosRepository.init(tmp_path)
    for item in src.rglob("*"):
        if item.is_file():
            dest = tmp_path / item.relative_to(src)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(item, dest)

    run_pipeline(
        repo,
        profile="fast",
        actor_type="human",
        actor_id="engineer",
        commit_message="baseline fsae rear wing",
    )
    return repo


def test_mcp_server_registers_all_tools_resources_and_prompts(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    server = create_mcp_server(repo.root)

    async def inspect_mcp() -> None:
        tools = await server.list_tools()
        tool_names = {t.name for t in tools}
        expected_tools = {
            "talos_repo_status",
            "talos_list_snapshots",
            "talos_diff_snapshots",
            "talos_trace_lineage",
            "talos_explain_gate_failure",
            "talos_query_audit_ledger",
            "talos_run_pipeline",
            "talos_propose_sweep",
            "talos_generate_report",
        }
        assert expected_tools.issubset(tool_names)

        resources = await server.list_resources()
        res_uris = {str(r.uri) for r in resources}
        assert "talos://repo/status" in res_uris
        assert "talos://dag/current" in res_uris
        assert "talos://audit/budget" in res_uris

        templates = await server.list_resource_templates()
        tmpl_uris = {str(t.uri_template) for t in templates}
        assert "talos://snapshots/{snapshot_id}/summary" in tmpl_uris

        prompts = await server.list_prompts()
        prompt_names = {p.name for p in prompts}
        assert {
            "diagnose_lap_regression",
            "review_aero_branch",
            "prepare_fsae_design_defense",
        }.issubset(prompt_names)

        # Call a tool and read resources/prompts over the MCP server API
        status_res = await server.read_resource("talos://repo/status")
        status_json = json.loads(status_res[0].content)
        assert status_json["status"]["branch"] == "main"

        dag_res = await server.read_resource("talos://dag/current")
        dag_json = json.loads(dag_res[0].content)
        assert [n["id"] for n in dag_json["nodes"]] == ["geometry", "aero", "aero_map", "lap_sim"]

        budget_res = await server.read_resource("talos://audit/budget")
        budget_json = json.loads(budget_res[0].content)
        assert budget_json["total_derivations"] >= 4

        head_id = status_json["status"]["head_snapshot"]
        snap_res = await server.read_resource(f"talos://snapshots/{head_id}/summary")
        snap_json = json.loads(snap_res[0].content)
        assert snap_json["snapshot"]["id"] == head_id

        p_res = await server.get_prompt(
            "diagnose_lap_regression",
            {"base_ref": "main", "head_ref": "HEAD", "circuit": "fsae_autocross"},
        )
        assert len(p_res.messages) >= 1
        assert "fsae_autocross" in str(p_res.messages[0].content)

        tool_out = await server.call_tool("talos_repo_status", {})
        assert tool_out is not None

    asyncio.run(inspect_mcp())


def test_mcp_guardrails_block_protected_branch_and_budget_overrun(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    svc = TalosMcpService(repo.root)
    main_head_before = repo.status()["head_snapshot"]

    # Guardrail 1: AI agent CANNOT commit directly onto protected branch `main`
    with pytest.raises(ValueError, match="Branch protection"):
        svc.run_pipeline_guarded(
            profile="fast",
            commit_message="agent trying to commit directly to main",
        )
    assert repo.status()["head_snapshot"] == main_head_before

    # Guardrail 2: AI agent CANNOT request budget above `budgets.agent_max_atr_units`
    with pytest.raises(ValueError, match="Budget guardrail"):
        svc.run_pipeline_guarded(
            profile="fast",
            commit_message=None,
            max_atr_units=50.0,
        )

    # Read-only / non-committing run within agent cap succeeds cleanly
    res = svc.run_pipeline_guarded(profile="fast", commit_message=None)
    assert res["passed"] is True
    assert res["cache_hits"] == 4


def test_mcp_propose_sweep_lineage_diff_and_report(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    svc = TalosMcpService(repo.root)
    main_head_before = repo.status()["head_snapshot"]

    sweep = svc.propose_sweep(
        base_ref="main",
        branch_prefix="agent/flap-opt",
        param_overrides_list=[
            {"params/wing.yaml": {"flap.aoa_deg": 18.0}},
            {"params/wing.yaml": {"flap.aoa_deg": 24.0}},
            {"params/wing.yaml#flap.aoa_deg": 28.0},
        ],
        profile="fast",
    )

    # Original branch (`main`) must be restored and NEVER mutated!
    assert repo.status()["branch"] == "main"
    assert repo.status()["head_snapshot"] == main_head_before
    assert len(sweep["candidates"]) == 3
    assert len(sweep["pareto_branches"]) >= 1
    assert sweep["total_atr_units"] <= sweep["atr_budget_cap"]

    best_branch = sweep["candidates"][0]["branch"]
    assert best_branch.startswith("agent/flap-opt-")

    # Verify audit ledger records agent-attributed derivations!
    agent_audit = svc.query_audit_ledger(actor_type="agent")
    assert len(agent_audit["entries"]) >= 4
    assert all(e["actor_type"] == "agent" for e in agent_audit["entries"])

    # Verify diff, lineage, and report tools against the agent-proposed branch
    diff = svc.diff_snapshots("main", best_branch)
    assert diff["weighted_lap_time_s"]["head"] is not None
    assert len(diff["circuits"]) >= 3

    lineage = svc.trace_lineage(best_branch, "build/lap_results.json")
    assert len(lineage["upstream"]) >= 1

    report_md = svc.generate_report("main", best_branch, format="fsae_design")
    assert "# Formula Student / FSAE Design Justification Brief" in report_md
    assert best_branch in report_md


def test_mcp_explain_gate_failure_detects_legality_violation(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    svc = TalosMcpService(repo.root)

    # Create a branch with an illegal wing span (1600 mm > FSAE-2026 1400 mm box!)
    repo.branch_create("feat/illegal-span")
    repo.checkout("feat/illegal-span")
    wing_path = tmp_path / "params" / "wing.yaml"
    wing = yaml.safe_load(wing_path.read_text())
    wing["span_mm"] = 1600.0
    wing_path.write_text(yaml.safe_dump(wing, sort_keys=False))

    rep = run_pipeline(
        repo,
        profile="fast",
        actor_type="human",
        commit_message="test illegal span wing",
    )
    assert rep.passed is False

    diag = svc.explain_gate_failure("feat/illegal-span")
    assert diag["passed"] is False
    failing_names = {g["name"] for g in diag["failing_gates"]}
    assert "legality_box_compliant" in failing_names
    assert len(diag["legality_violations"]) >= 2
    assert any("y_max" in v for v in diag["legality_violations"])
