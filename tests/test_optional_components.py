"""Exercise optional feature boundaries without creating or changing an environment."""

import importlib
import os
import subprocess
import sys

import pytest
from plugin_support import needs
from talos_ci import _optional
from talos_ci.cli.main import app
from talos_ci.plugins import PLUGIN_GROUP
from talos_ci.workers import WorkerSpec, get_worker_spec
from typer.testing import CliRunner


def test_base_cli_and_local_sync_with_optional_modules_blocked(distributions, tmp_path):
    distributions.install("broken_dist", {PLUGIN_GROUP: {"broken": "broken_plugin:PLUGIN"}})
    script = """
import os
import sys
from pathlib import Path

optional = (
    "click", "yaml", "numpy", "pyarrow", "scipy", "neuralfoil", "talos_lapsim",
    "fastapi", "uvicorn", "mcp", "argon2", "jwt", "websockets", "cascadio", "trimesh", "h5py", "OCP",
    "talos_motorsport", "talos_lapsim_plugin", "talos_openfoam", "broken_plugin",
)
sys.modules.update(dict.fromkeys(optional))

from typer.testing import CliRunner
import talos_ci
from talos_ci.cli.main import app
from talos_ci.remote.http import HttpRemoteBackend

runner = CliRunner()

def run(*args):
    result = runner.invoke(app, list(args))
    assert result.exit_code == 0, (args, result.output, result.exception)

run("--help")
run("branch", "--help")
run("init", "repo")
os.chdir("repo")
Path("mesh-notes.txt").write_text("v1")
run("add", "mesh-notes.txt")
run("commit", "-m", "initial")
run("config", "core.editor", f"{sys.executable} -c pass")
run("commit", "--amend")
run("diff", "HEAD", "HEAD", "--json")
run("checkout", "main")
run("remote", "add", "origin", Path("../remote").resolve().as_uri())
run("push", "origin", "--json")
assert "talos_ci.pipeline" not in sys.modules
assert "talos_ci.server.app" not in sys.modules
assert "talos_ci.workers" not in sys.modules
assert "run_pipeline" in dir(talos_ci)
try:
    talos_ci.run_pipeline
except talos_ci._optional.MissingExtraError as exc:
    assert "install.sh | sh -s -- ci\\n" in str(exc)
else:
    raise AssertionError("the base install should report missing pipeline dependencies")
"""
    result = subprocess.run(
        [sys.executable, "-B", "-c", script],
        cwd=tmp_path,
        env={**os.environ, "TALOS_CONFIG_DIR": str(tmp_path / "config")},
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode == 0, result.stdout + result.stderr


@pytest.fixture
def block_modules(monkeypatch):
    find_spec = _optional.find_spec

    def block(*modules):
        monkeypatch.setattr(
            _optional, "find_spec", lambda name: None if name in modules else find_spec(name)
        )

    return block


@pytest.mark.parametrize(
    ("args", "module", "extra"),
    [
        (["run"], "yaml", "ci"),
        (["report", "a", "b"], "pyarrow", "ci"),
        (["worker", "start", "--server", "http://localhost"], "pydantic", "ci"),
        (["ui", "--no-open"], "fastapi", "server"),
        (["serve", "--data", "unused"], "uvicorn", "server"),
        (["mcp", "serve"], "mcp", "mcp"),
        (["circuits"], "talos_lapsim", "lapsim"),
        (["circuits"], "talos_lapsim_plugin", "lapsim"),
    ],
)
def test_cli_names_the_required_extra(args, module, extra, block_modules):
    block_modules(module)
    result = CliRunner().invoke(app, args)
    assert result.exit_code == 1
    assert f"curl -fsSL https://talosci.com/install.sh | sh -s -- {extra}\n" in result.output
    assert isinstance(result.exception, SystemExit)


@pytest.mark.parametrize("extra", ["aero", "lapsim", "openfoam", "motorsport", "all"])
def test_plugin_hints_include_package_preparation(extra):
    hint = _optional.install_hint(extra)
    assert "bash scripts/build-plugins.sh" in hint
    assert "TALOS_PLUGIN_DIR" in hint
    assert "build-plugins" not in _optional.install_hint("ci")


def test_ocp_is_only_required_by_cad_and_all(monkeypatch):
    monkeypatch.setattr(_optional, "find_spec", lambda name: None if name == "OCP" else name)
    for extra in _optional.COMPONENTS:
        assert _optional.missing_modules(extra) == (["OCP"] if extra in {"cad", "all"} else [])


def test_worker_specs_can_be_discovered_without_optional_engines(distributions, block_modules):
    distributions.install(
        "bench_dist",
        {"talos_ci.workers": {"bench.solve": "bench_specs:SOLVE"}},
        {
            "bench_specs": """
from talos_ci.workers import WorkerSpec

SOLVE = WorkerSpec("absent_solver.engine:run", "bench:v1", extra="aero")
"""
        },
    )
    block_modules("neuralfoil")
    spec = get_worker_spec("bench.solve")
    assert spec == WorkerSpec("absent_solver.engine:run", "bench:v1", hosted=True, extra="aero")
    with pytest.raises(_optional.MissingExtraError, match=r"sh -s -- aero\n"):
        spec.load()

    from talos_ci.worker_agent import TalosWorkerAgent

    assert TalosWorkerAgent


@pytest.mark.parametrize(
    ("worker", "extra"),
    [
        ("talos.workers.geometry", "aero"),
        ("neuralfoil_vlm", "aero"),
        ("openfoam_case", "openfoam"),
        ("talos.workers.lapsim_rust", "lapsim"),
    ],
)
def test_unregistered_component_workers_name_the_component(worker, extra, monkeypatch):
    from importlib.metadata import EntryPoints

    from talos_ci import workers

    monkeypatch.setattr(workers, "entry_points", lambda group: EntryPoints())
    with pytest.raises(ValueError, match=rf"needs the '{extra}' component") as error:
        get_worker_spec(worker)
    assert f"sh -s -- {extra}\n" in str(error.value)


@pytest.mark.parametrize(
    ("module", "package", "extra"),
    [
        ("talos_ci.workers.geometry", "talos_motorsport", "aero"),
        ("talos_ci.workers.aero_fast", "talos_motorsport", "aero"),
        ("talos_ci.workers.aero_map", "talos_motorsport", "aero"),
        ("talos_ci.workers.aero_openfoam", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.openfoam_case", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.openfoam_common", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.openfoam_fields", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.openfoam_geometry", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.openfoam_metrics", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.openfoam_templates", "talos_openfoam", "openfoam"),
        ("talos_ci.server.studies", "talos_openfoam", "openfoam"),
        ("talos_ci.workers.lapsim", "talos_lapsim_plugin", "lapsim"),
        ("talos_ci.server.lapsim_api", "talos_lapsim_plugin", "lapsim"),
        ("talos_ci.report.traces", "talos_lapsim_plugin", "lapsim"),
        ("talos_ci.track_tools", "talos_lapsim_plugin", "lapsim"),
    ],
)
def test_historical_imports_name_the_missing_component(module, package, extra, monkeypatch):
    for name in list(sys.modules):
        if name == module or name.partition(".")[0] == package:
            monkeypatch.delitem(sys.modules, name)
    monkeypatch.setitem(sys.modules, package, None)
    with pytest.raises(ModuleNotFoundError, match=rf"needs the '{extra}' component") as error:
        importlib.import_module(module)
    assert error.value.name == package
    assert isinstance(error.value, _optional.MissingExtraError)


@needs("aero", "lapsim")
def test_component_specs_keep_their_historical_names(block_modules):
    from talos_ci.workers import AERO_FAST, GEOMETRY, LAPSIM

    block_modules("neuralfoil", "talos_lapsim")
    assert get_worker_spec("talos.workers.lapsim") == LAPSIM
    assert get_worker_spec("talos.workers.geometry") == GEOMETRY
    assert get_worker_spec("neuralfoil_vlm") == AERO_FAST
    assert AERO_FAST.digest
    assert LAPSIM.digest
    assert callable(GEOMETRY.load())
    with pytest.raises(_optional.MissingExtraError, match=r"sh -s -- aero\n"):
        AERO_FAST.load()
    with pytest.raises(_optional.MissingExtraError, match=r"sh -s -- lapsim\n"):
        LAPSIM.load()


@needs("lapsim")
def test_hosted_lapsim_endpoints_report_plugin_unavailable(block_modules):
    from fastapi import HTTPException
    from talos_ci.server.lapsim_api import (
        LapSimPreviewRequest,
        TrackImportRequest,
        import_track,
        preview_lapsim,
    )

    block_modules("talos_lapsim")
    with pytest.raises(HTTPException) as preview:
        preview_lapsim("repo", LapSimPreviewRequest(), None)
    with pytest.raises(HTTPException) as track:
        import_track(
            "repo", TrackImportRequest(filename="track.csv", content="x,y"), None, None, None
        )
    for error in (preview, track):
        assert error.value.status_code == 503
        assert "sh -s -- lapsim\n" in error.value.detail
