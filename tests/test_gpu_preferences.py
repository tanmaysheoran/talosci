"""Exercise the saved GPU policy through the real native VCS with no device."""

import json
import os
import shutil
import struct
import subprocess
import sys

import click
import pytest
from talos_ci import TalosRepository, _native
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


def test_backend_config_hierarchy_and_validation(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    monkeypatch.chdir(tmp_path)
    cli = CliRunner()
    default = cli.invoke(app, ["gpu"])
    assert default.exit_code == 0
    assert "GPU backend: cuda" in default.stdout
    assert "Use GPU when available: no" in default.stdout

    assert cli.invoke(app, ["config", "--global", "compute.backend", "vulkan"]).exit_code == 0
    assert "GPU backend: vulkan" in cli.invoke(app, ["gpu"]).stdout
    TalosRepository.init(".", offline=True)
    inherited = cli.invoke(app, ["config", "compute.backend"])
    assert inherited.exit_code == 0
    assert inherited.stdout.strip() == "vulkan"
    assert cli.invoke(app, ["config", "compute.backend", "cuda"]).exit_code == 0
    assert "GPU backend: cuda" in cli.invoke(app, ["gpu"]).stdout
    invalid = cli.invoke(app, ["config", "compute.backend", "metal"])
    assert invalid.exit_code != 0
    assert "compute.backend must be cuda or vulkan" in invalid.stderr
    for scope, expected in (([], "cuda"), (["--global"], "vulkan")):
        listing = cli.invoke(app, ["config", "--list", "--json", *scope])
        assert listing.exit_code == 0
        assert json.loads(listing.stdout)["compute.backend"] == expected
    assert cli.invoke(app, ["config", "--unset", "compute.backend"]).exit_code == 0
    assert "GPU backend: vulkan" in cli.invoke(app, ["gpu"]).stdout
    assert cli.invoke(app, ["config", "--global", "--unset", "compute.backend"]).exit_code == 0
    assert "GPU backend: cuda" in cli.invoke(app, ["gpu"]).stdout


def test_vulkan_status_and_build_do_not_probe_cuda(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    monkeypatch.chdir(tmp_path)
    global_config_set("compute.backend", "vulkan")
    monkeypatch.setenv("TALOS_UGRID_VULKAN", "relative.so")
    plugin_path = tmp_path / "plugin.so"
    monkeypatch.setenv("TALOS_STL_VULKAN", str(plugin_path))

    def unexpected_cuda_call(*args):
        pytest.fail("Vulkan status must not probe or build CUDA")

    monkeypatch.setattr(shutil, "which", unexpected_cuda_call)
    monkeypatch.setattr(_native, "cuda_build", unexpected_cuda_call)
    monkeypatch.setattr(_native, "cuda_cache_path", unexpected_cuda_call)

    cli = CliRunner()
    status = cli.invoke(app, ["gpu"])
    assert status.exit_code == 0
    assert "GPU backend: vulkan" in status.stdout
    assert "OpenFOAM: CPU only" in status.stdout
    assert "TALOS_UGRID_VULKAN: relative.so (requires an absolute path)" in status.stdout
    assert f"TALOS_STL_VULKAN: {plugin_path} (file not found)" in status.stdout
    assert "CUDA" not in status.output

    plugin_path.touch()
    assert f"TALOS_STL_VULKAN: {plugin_path} (configured)" in cli.invoke(app, ["gpu"]).stdout

    build = cli.invoke(app, ["gpu", "--build"])
    assert build.exit_code == 1
    assert "Vulkan plugins are built separately" in build.stderr
    assert "https://docs.talosci.com/handbook/compute/" in build.stderr
    assert "CUDA" not in build.output


@pytest.mark.parametrize(
    ("command", "expected"),
    [
        (["config"], ("compute.backend", "cuda (default) or vulkan", "off by default")),
        (["gpu"], ("--build", "CUDA only", "Vulkan plugins are built separately")),
        (["add"], ("--gpu", "--no-gpu", "compute.gpu", "compute.backend")),
        (["checkout"], ("--gpu", "--no-gpu", "compute.gpu", "compute.backend")),
        (["hydrate"], ("--gpu", "--no-gpu", "compute.gpu", "compute.backend")),
        (["mesh", "verify"], ("--gpu", "--no-gpu", "compute.gpu", "compute.backend")),
    ],
)
def test_gpu_help(command, expected):
    result = CliRunner().invoke(app, [*command, "--help"], terminal_width=140)
    assert result.exit_code == 0
    output = click.unstyle(result.stdout)
    for phrase in expected:
        assert phrase in output
    assert "--backend" not in output


@pytest.mark.parametrize(("backend", "label"), [("cuda", "CUDA"), ("vulkan", "Vulkan")])
def test_cli_fallback_and_per_command_override(tmp_path, monkeypatch, backend, label):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    global_config_set("compute.gpu", "true")
    repo = TalosRepository.init(tmp_path, offline=True)
    repo.config_set("compute.backend", backend)
    repo.config_set("codec.ugrid", "true")
    monkeypatch.delenv("TALOS_UGRID_CUDA", raising=False)
    monkeypatch.setenv(f"TALOS_UGRID_{backend.upper()}", str(tmp_path / "unavailable.so"))
    if backend == "vulkan":
        compiler_dir = tmp_path / "bin"
        compiler_dir.mkdir()
        nvcc = compiler_dir / "nvcc"
        nvcc_marker = tmp_path / "nvcc-ran"
        nvcc.write_text(f'#!/bin/sh\n: > "{nvcc_marker}"\nexit 1\n')
        nvcc.chmod(0o755)
        monkeypatch.setenv("PATH", str(compiler_dir), prepend=os.pathsep)

    model = tmp_path / "test.b8.ugrid"
    raw = struct.pack(">7I", 20000, 0, 0, 0, 0, 0, 0) + b"".join(
        struct.pack(">3d", i / 197, i % 97, i / 271) for i in range(20000)
    )
    model.write_bytes(raw)

    def run(*args):
        return subprocess.run(
            [sys.executable, "-m", "talos_ci.cli.main", *args],
            cwd=tmp_path,
            text=True,
            capture_output=True,
            check=True,
        )

    result = run("add", model.name, "--json", "--lazy")
    assert json.loads(result.stdout)[0]["encoding"] == "ugrid-v1"
    assert f"{label} calls: UGRID" in result.stderr
    assert "CPU fallbacks:" in result.stderr and "CPU fallbacks: 0" not in result.stderr
    repo.commit("mesh", author="Test")
    model.unlink()
    result = run("checkout", "main", "--no-gpu", "--force")
    assert label not in result.stderr
    assert model.read_bytes() == raw
    run("checkout", "main", "--lazy", "--force")
    assert not model.exists()
    repo.config_set("compute.gpu", "false")
    result = run("hydrate", model.name, "--gpu")
    assert f"{label} calls: UGRID" in result.stderr
    assert "CPU fallbacks:" in result.stderr and "CPU fallbacks: 0" not in result.stderr
    assert model.read_bytes() == raw
    assert repo.config_get("compute.gpu") == "false"
    if backend == "vulkan":
        assert "CUDA" not in result.stderr
        assert not nvcc_marker.exists()


@pytest.mark.skipif(sys.platform != "linux" or not shutil.which("cc"), reason="Linux C ABI fixture")
@pytest.mark.parametrize(
    ("backend", "symbol"),
    [
        ("cuda", "rank_mesh_v1"),
        ("vulkan", "talos_stl_vulkan_v1"),
    ],
)
def test_rank_plugin_selection_validation_and_restore(tmp_path, monkeypatch, backend, symbol):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "config"))
    library = tmp_path / "rank.so"
    source = r"""
#include <stdint.h>
#include <stdlib.h>
int ENTRY(const uint32_t *in, int n, uint32_t *vertices, uint64_t *keys,
          uint32_t *ids, uint32_t *count, float *times) {
    *count = 1;
    for (int j = 0; j < 3; j++) vertices[j] = in[j];
    for (int i = 0; i < n; i++) {
        keys[i] = 0;
        ids[i] = (uint32_t)i << 2;
    }
    if (getenv("BAD_ROTATION")) ids[n-1] |= 1;
    return 0;
}
"""
    subprocess.run(
        ["cc", "-x", "c", "-shared", "-fPIC", f"-DENTRY={symbol}", "-o", library, "-"],
        input=source,
        text=True,
        check=True,
    )
    monkeypatch.setenv(f"TALOS_STL_{backend.upper()}", str(library))
    other = "CUDA" if backend == "vulkan" else "VULKAN"
    monkeypatch.setenv(f"TALOS_STL_{other}", str(tmp_path / "missing.so"))
    count = 2048
    data = (
        bytes(80)
        + struct.pack("<I", count)
        + struct.pack("<12fH", 0, 0, 0, *([1, 2, 3] * 3), 0) * count
    )
    layouts = []
    for mode in ("cpu", "rank", "invalid", "adaptive"):
        folder = tmp_path / mode
        repo = TalosRepository.init(str(folder), offline=True)
        repo.config_set("compute.backend", backend)
        repo.config_set("compute.gpu", "true")
        if mode == "adaptive":
            repo.config_set("codec.adaptive", "true")
        target = folder / "wing.stl"
        target.write_bytes(data)
        env = os.environ.copy()
        if mode == "invalid":
            env["BAD_ROTATION"] = "yes"
        result = subprocess.run(
            [
                sys.executable,
                "-m",
                "talos_ci.cli.main",
                "add",
                "wing.stl",
                "--json",
                "--no-gpu" if mode == "cpu" else "--gpu",
            ],
            cwd=folder,
            text=True,
            capture_output=True,
            env=env,
            check=True,
        )
        if mode == "cpu":
            assert "calls:" not in result.stderr
        elif mode == "invalid":
            assert "CPU fallbacks: 1" in result.stderr
        else:
            assert "STL 1; CPU fallbacks: 0" in result.stderr
        report = json.loads(result.stdout)[0]
        if mode != "adaptive":
            assert report["encoding"] == "mesh-cells-v1"
            layouts.append(sorted(p.name for p in (folder / ".talos/store/chunks").rglob("*.chk")))
        repo.commit("mesh", author="Test")
        target.unlink()
        repo.set_gpu_preference(False)
        repo.checkout("main", force=True)
        assert target.read_bytes() == data
    assert layouts[0] and layouts[0] == layouts[1] == layouts[2]
