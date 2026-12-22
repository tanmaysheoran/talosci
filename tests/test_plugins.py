"""Verify plugin discovery and a complete pipeline with only a generic worker plugin."""

import json
import subprocess
import sys

import pytest
import yaml
from plugin_support import missing_components, seed_plain, seed_template
from talos_ci import run_pipeline
from talos_ci._optional import MissingExtraError
from talos_ci.cli.main import app
from talos_ci.plugins import (
    PLUGIN_GROUP,
    PluginError,
    load_plugins,
    plugin_reports,
    plugin_templates,
    single_hook,
)
from talos_ci.report import (
    build_enriched_diff,
    explain_gate_failures,
    generate_fsae_design_html,
    generate_review_report,
)
from talos_ci.report.builder import report_formats
from talos_ci.templates import available_templates, template_path
from talos_ci.workers import get_worker_digest, get_worker_spec
from typer.testing import CliRunner


def _edit(repo, name, **values):
    path = repo.root / "params" / name
    data = yaml.safe_load(path.read_text())
    next(iter(data.values())).update(values)
    path.write_text(yaml.safe_dump(data, sort_keys=False))


def _hits(report):
    return {stage.stage: stage.cache_hit for stage in report.stages}


def test_generic_pipeline_reuses_derivations_and_evaluates_gates(fixture_plugin, tmp_path):
    repo = seed_template(tmp_path / "repo", "fixture-panel")
    first = run_pipeline(repo, commit_message="baseline")
    assert first.passed
    assert _hits(first) == {"mesh": False, "load": False, "score": False}
    assert (repo.root / "build" / "panel.stl").stat().st_size > 84

    repeat = run_pipeline(repo)
    assert _hits(repeat) == {"mesh": True, "load": True, "score": True}
    assert [s.derivation_key for s in repeat.stages] == [s.derivation_key for s in first.stages]

    _edit(repo, "material.yaml", strength=2.5)
    assert _hits(run_pipeline(repo)) == {"mesh": True, "load": True, "score": False}

    _edit(repo, "panel.yaml", tilt_deg=30.0)
    failed = run_pipeline(repo)
    assert _hits(failed) == {"mesh": False, "load": False, "score": False}
    status = {gate.name: gate.status for gate in failed.gates}
    assert status["load_limit"] == "fail"
    assert status["score_change"] == "warn"
    assert status["compute_budget"] == "pass"
    assert not failed.passed


def test_stage_parameters_follow_the_worker_instead_of_the_stage_name(fixture_plugin, tmp_path):
    repo = seed_template(tmp_path / "repo", "fixture-panel")
    path = repo.root / "talos.yaml"
    config = yaml.safe_load(path.read_text())
    config["stages"]["geometry"] = config["stages"].pop("load") | {"depends_on": ["mesh"]}
    config["stages"]["score"]["inputs"]["load"] = "geometry.result"
    config["gates"] = []
    path.write_text(yaml.safe_dump(config, sort_keys=False))

    def run(**project):
        config["project"] = {"name": "panel", **project}
        path.write_text(yaml.safe_dump(config, sort_keys=False))
        report = run_pipeline(repo, commit_message=f"run {project}")
        params = {
            item["derivation"]["stage"]: item["derivation"]["params"]
            for item in repo.snapshot_derivations("HEAD")
        }
        return report, params

    _, params = run()
    assert params["mesh"] == {"_panel_profile": "fsae-2026"}
    assert params["geometry"] == {"pressure": 2.0}

    report, params = run(regulation_profile="bench")
    assert _hits(report) == {"mesh": False, "geometry": True, "score": True}
    assert params["mesh"] == {"_panel_profile": "bench"}

    report, params = run(
        regulation_profile="bench", regulations={"min_ground_clearance_mm": 40.0}
    )
    assert params["mesh"] == {"_panel_profile": "bench", "_limit_mm": 40.0}
    assert next(s.metrics for s in report.stages if s.stage == "mesh")["limit_mm"] == 40.0


def test_missing_worker_is_reported_before_any_stage_runs(fixture_plugin, tmp_path):
    repo = seed_template(tmp_path / "repo", "fixture-panel")
    path = repo.root / "talos.yaml"
    path.write_text(path.read_text().replace("worker: fixture.score", "worker: fixture.absent"))
    events = []
    with pytest.raises(ValueError, match=r"Unknown worker 'fixture\.absent'.*fixture\.mesh"):
        run_pipeline(repo, on_event=lambda kind, _meta: events.append(kind))
    assert events == ["log"]
    assert repo.list_all_derivations() == []


def test_diff_and_reports_combine_plugin_fields_with_safe_defaults(fixture_plugin, tmp_path):
    repo = seed_template(tmp_path / "repo", "fixture-panel")
    run_pipeline(repo, commit_message="baseline")
    repo.branch_create("tilt")
    repo.checkout("tilt")
    _edit(repo, "panel.yaml", tilt_deg=14.0)
    run_pipeline(repo, commit_message="more tilt")

    diff = build_enriched_diff(repo, "main", "tilt", include_traces=False, max_trace_points=50)
    assert diff["panel_score"]["pct"] == pytest.approx(40.0)
    assert diff["panel_options"] == {"traces": False, "points": 50}
    assert diff["mesh_paths"] == ["build/panel.stl"]
    assert diff["aero_delta"]["full_car"]["front_balance_pct"] is None
    assert diff["geometry_check"] == {"base": None, "head": None}
    assert (diff["weighted_lap_time_s"], diff["circuits"], diff["traces"]) == (None, [], {})

    diagnosis = explain_gate_failures(repo, "tilt")
    assert [gate["name"] for gate in diagnosis["warning_gates"]] == ["score_change"]
    assert diagnosis["legality_violations"] == diagnosis["circuit_regressions"] == []

    assert "fixture_brief" in report_formats()
    brief = generate_review_report(repo, "main", "tilt", format="fixture_brief")
    assert brief == "# Fixture brief (fixture_brief): main to tilt\n"
    with pytest.raises(ValueError, match="Unknown report format 'absent'"):
        generate_review_report(repo, "main", "tilt", format="absent")

    markdown = generate_review_report(repo, "main", "tilt")
    assert markdown.startswith("# TalosCI Engineering Review: `main` → `tilt`")
    assert "Surface Deviation (Hausdorff)" in markdown
    assert "`panel.tilt_deg`" in markdown
    if missing_components("aero"):
        assert "| `score` | `score` | 0.600 | 0.840 | +0.240 (+40.00%) |" in markdown


def test_cli_runs_a_plugin_example_and_shows_gated_metrics(fixture_plugin, tmp_path):
    def talos(*args, code=0):
        result = subprocess.run(
            [sys.executable, "-m", "talos_ci.cli.main", *args],
            cwd=tmp_path,
            capture_output=True,
            text=True,
            check=False,
            timeout=60,
        )
        assert result.returncode == code, result.stdout + result.stderr
        return result.stdout + result.stderr

    talos("init", "--offline", "--example", "fixture-panel")
    report = json.loads(talos("run", "--commit", "baseline", "--json"))
    assert (report["passed"], report["cache_misses"]) == (True, 3)
    assert "CACHE HIT" in talos("run")
    assert "fixture_brief" in talos("report", "HEAD", "HEAD", "--format", "fixture_brief")
    assert "unknown format 'absent'" in talos("report", "HEAD", "HEAD", "-f", "absent", code=2)


def test_metric_summary_puts_gated_metrics_first():
    from talos_ci.cli.simulation import _metric_summary
    from talos_ci.pipeline.gates import GateEvalResult

    gate = GateEvalResult(
        name="limit",
        stage="solve",
        expression="metrics.total <= 3 and delta.drift < 1",
        status="pass",
        severity="fail",
        detail="",
    )
    metrics = {f"part_{n}": n for n in range(9)} | {"total": 1.23456, "nested": {"a": 1}}
    summary = _metric_summary("solve", metrics, [gate])
    assert summary == "total=1.235, part_0=0, part_1=1, part_2=2, part_3=3, part_4=4"


@pytest.mark.parametrize(
    ("source", "message"),
    [
        ("PLUGIN = ['router']", "must declare a mapping"),
        ("raise ImportError('no solver')", "could not be loaded: no solver"),
        ("PLUGIN = {'enrich_diff': 'extra_plugin:absent'}", "could not load 'extra_plugin:absent'"),
        ("PLUGIN = {'web': 'relative/web'}", "'web' as an absolute path"),
        ("PLUGIN = {'web': 123}", "'web' as an absolute path"),
        ("PLUGIN = {'templates': {'bench': 'examples'}}", "'templates.bench' as an absolute path"),
        ("PLUGIN = {'templates': {'bench': None}}", "'templates.bench' as an absolute path"),
        ("PLUGIN = {'templates': []}", "'templates' as a mapping"),
        ("PLUGIN = {'reports': ['markdown']}", "'reports' as a mapping"),
    ],
)
def test_invalid_plugins_are_named_in_errors(source, message, distributions):
    distributions.install(
        "extra_dist", {PLUGIN_GROUP: {"extra": "extra_plugin:PLUGIN"}}, {"extra_plugin": source}
    )
    with pytest.raises(PluginError, match="extra") as error:
        for plugin in load_plugins():
            plugin.hook("enrich_diff")
            plugin.web_assets()
        plugin_templates()
        plugin_reports()
    assert message in str(error.value)


def test_duplicate_registrations_are_rejected(fixture_plugin, distributions, tmp_path):
    distributions.install(
        "worker_copy", {"talos_ci.workers": {"fixture.mesh": "talos_fixture:LOAD"}}
    )
    with pytest.raises(ValueError, match=r"Multiple workers registered with name 'fixture\.mesh'"):
        get_worker_spec("fixture.mesh")
    assert get_worker_digest("fixture.load") == "fixture-load:v1"

    repo = seed_template(tmp_path / "repo", "fixture-panel")
    distributions.install(
        "extra_dist",
        {PLUGIN_GROUP: {"extra": "extra_plugin:PLUGIN"}},
        {
            "extra_plugin": """
def enrich(repo, base, head, **options):
    return {"files": []}

PLUGIN = {
    "templates": {"fixture-panel": "/unused"},
    "reports": {"fixture_brief": "extra_plugin:enrich"},
    "enrich_diff": "extra_plugin:enrich",
    "legality_margins": "extra_plugin:enrich",
}
"""
        },
    )
    repo.add(["talos.yaml"])
    repo.commit("configuration")
    with pytest.raises(PluginError, match=r"redefines templates \['fixture-panel'\]"):
        plugin_templates()
    with pytest.raises(PluginError, match=r"redefines reports \['fixture_brief'\]"):
        plugin_reports()
    with pytest.raises(PluginError, match=r"cannot replace engineering diff fields \['files'\]"):
        build_enriched_diff(repo, "HEAD", "HEAD")

    distributions.install(
        "margin_copy",
        {PLUGIN_GROUP: {"margins": "margin_plugin:PLUGIN"}},
        {"margin_plugin": "PLUGIN = {'legality_margins': 'margin_plugin:PLUGIN'}"},
    )
    with pytest.raises(PluginError, match="all provide 'legality_margins'"):
        single_hook("legality_margins")

    distributions.install("fixture_copy", {PLUGIN_GROUP: {"fixture": "talos_fixture:PLUGIN"}})
    with pytest.raises(PluginError, match="Multiple plugins registered with name 'fixture'"):
        load_plugins()


def test_operator_examples_take_precedence_and_names_cannot_escape(
    fixture_plugin, tmp_path, monkeypatch
):
    examples = tmp_path / "examples"
    for name in ("fixture-panel", "bench"):
        (examples / name).mkdir(parents=True)
        (examples / name / "talos.yaml").write_text("version: 1\nstages: {}\n")
    (examples / "notes").mkdir()
    monkeypatch.setenv("TALOS_EXAMPLES_DIR", str(examples))
    assert template_path("fixture-panel") == examples / "fixture-panel"
    assert {"bench", "fixture-panel"} <= set(available_templates())
    assert "notes" not in available_templates()
    for name in ("../examples/bench", str(examples / "bench"), "absent"):
        with pytest.raises(ValueError, match="Unknown example"):
            template_path(name)


@pytest.mark.skipif(not missing_components("aero"), reason="The aero component is installed")
def test_host_without_motorsport_explains_reports_and_examples(tmp_path, monkeypatch):
    repo = seed_plain(tmp_path / "repo")
    assert generate_review_report(repo, "HEAD", "HEAD").startswith("# TalosCI Engineering Review")
    for call in (
        lambda: generate_review_report(repo, "HEAD", "HEAD", format="fsae_design"),
        lambda: generate_fsae_design_html(repo, "HEAD", "HEAD"),
    ):
        with pytest.raises(MissingExtraError, match="needs the 'aero' component"):
            call()
    monkeypatch.chdir(repo.root)
    result = CliRunner().invoke(app, ["report", "HEAD", "HEAD", "--fsae-design"])
    assert result.exit_code == 1
    assert "sh -s -- aero" in result.output
    result = CliRunner().invoke(app, ["init", "new", "--example", "fsae-rear-wing"])
    assert result.exit_code == 2
    assert "motorsport" in result.output
    assert not (repo.root / "new").exists()
