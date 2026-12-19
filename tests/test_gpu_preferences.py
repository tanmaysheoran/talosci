"""Exercise the saved GPU policy through the real native VCS with no device."""

import json
import os
import struct
import subprocess
import sys

from talos_ci import TalosRepository
from talos_ci.cli.main import app
from talos_ci.vcs import global_config_set
from typer.testing import CliRunner


def test_compute_hierarchy_and_validation(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    monkeypatch.chdir(tmp_path)
    repo = TalosRepository.init(".", offline=True)
    cli = CliRunner()
    assert cli.invoke(app, ["config", "--global", "compute.gpu", "true"]).exit_code == 0
    assert repo.config_get("compute.gpu") == "true"
    assert cli.invoke(app, ["config", "compute.gpu", "false"]).exit_code == 0
    assert repo.config_get("compute.gpu") == "false"
    assert cli.invoke(app, ["config", "compute.gpu", "maybe"]).exit_code != 0
    assert repo.config_list()["compute.gpu"] == "false"
    assert repo.config_list(global_only=True)["compute.gpu"] == "true"
    assert cli.invoke(app, ["config", "--unset", "compute.gpu"]).exit_code == 0
    assert repo.config_get("compute.gpu") == "true"
    assert "Use GPU when available: yes" in cli.invoke(app, ["gpu"]).output


def test_cli_fallback_and_per_command_override(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    global_config_set("compute.gpu", "true")
    repo = TalosRepository.init(tmp_path, offline=True)
    repo.config_set("codec.ugrid", "true")
    model = tmp_path / "test.b8.ugrid"
    # Smooth coordinates with changing low bytes make the shuffle profitable.
    raw = struct.pack(">7I", 20000, 0, 0, 0, 0, 0, 0) + b"".join(
        struct.pack(">3d", i / 197, i % 97, i / 271) for i in range(20000)
    )
    model.write_bytes(raw)

    def run(*args):
        return subprocess.run(
            [sys.executable, "-m", "talos_ci.cli.main", *args],
            env=os.environ | {"TALOS_UGRID_CUDA": str(tmp_path / "unavailable.so")},
            cwd=tmp_path,
            text=True,
            capture_output=True,
            check=True,
        )

    result = run("add", model.name, "--json", "--lazy")
    assert json.loads(result.stdout)[0]["encoding"] == "ugrid-v1"
    assert "CPU fallbacks:" in result.stderr and "CPU fallbacks: 0" not in result.stderr
    repo.commit("mesh", author="Test")
    model.unlink()
    result = run("checkout", "main", "--no-gpu", "--force")
    assert "CUDA" not in result.stderr
    assert model.read_bytes() == raw
    run("checkout", "main", "--lazy", "--force")
    assert not model.exists()
    repo.config_set("compute.gpu", "false")
    result = run("hydrate", model.name, "--gpu")
    assert "CPU fallbacks:" in result.stderr and model.read_bytes() == raw
    assert repo.config_get("compute.gpu") == "false"
