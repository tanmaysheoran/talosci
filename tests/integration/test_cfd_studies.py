"""Tests for M5: hardened Docker runner, OpenFOAM scaling/signs/grids, and CFD studies."""

from __future__ import annotations

import json
import os
import stat
import threading
import time
from pathlib import Path

import numpy as np
import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.server import ServerSettings, create_app
from talos_ci.stl_tools import stl_bbox, write_binary_stl
from talos_ci.workers import RunCancelledError, WorkerContext
from talos_ci.workers.aero_map import compile_aero_map
from talos_ci.workers.aero_openfoam import (
    generate_openfoam_case,
    parse_force_coeffs,
    run_openfoam_worker,
)
from talos_ci.workers.docker_runner import run_container

WRITE = {"X-Talos-Request": "1"}


def _cube_triangles(scale: float = 100.0):
    v = [
        np.array([0, 0, 0], dtype=np.float32) * scale,
        np.array([1, 0, 0], dtype=np.float32) * scale,
        np.array([1, 1, 0], dtype=np.float32) * scale,
        np.array([0, 1, 0], dtype=np.float32) * scale,
        np.array([0, 0, 1], dtype=np.float32) * scale,
        np.array([1, 0, 1], dtype=np.float32) * scale,
        np.array([1, 1, 1], dtype=np.float32) * scale,
        np.array([0, 1, 1], dtype=np.float32) * scale,
    ]
    faces = [
        (0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7),
        (0, 1, 5), (0, 5, 4), (2, 3, 7), (2, 7, 6),
        (0, 4, 7), (0, 7, 3), (1, 2, 6), (1, 6, 5),
    ]
    return [(v[a], v[b], v[c]) for a, b, c in faces]


def _install_fake_docker(tmp_path: Path, body: str) -> Path:
    bin_dir = tmp_path / "fakebin"
    bin_dir.mkdir(exist_ok=True)
    docker_script = bin_dir / "docker"
    docker_script.write_text("#!/usr/bin/env bash\n" + body, encoding="utf-8")
    docker_script.chmod(docker_script.stat().st_mode | stat.S_IEXEC)
    return bin_dir


def test_fake_docker_runner_flags_allowlist_sentinel_and_kill(tmp_path: Path, monkeypatch) -> None:
    args_log = tmp_path / "docker_args.log"
    kills_log = tmp_path / "docker_kills.log"
    bin_dir = _install_fake_docker(
        tmp_path,
        f"""
if [ "$1" = "kill" ]; then
  echo "$@" >> "{kills_log}"
  exit 0
fi
printf '%s\\n' "$@" > "{args_log}"
if [ "${{FAKE_MISSING_SENTINEL:-0}}" = "1" ]; then
  echo "TALOS_MOUNT_MISSING" >&2
  exit 86
fi
if [ "${{FAKE_SLEEP:-0}}" = "1" ]; then
  echo "running..."
  sleep 10
  exit 0
fi
echo "fake ok"
exit 0
""",
    )
    monkeypatch.setenv("PATH", f"{bin_dir}:{os.environ.get('PATH', '')}")

    case_dir = tmp_path / "case"
    case_dir.mkdir()

    # 1. Disallowed image rejected
    with pytest.raises(ValueError, match="allowlist"):
        run_container(
            case_dir=case_dir,
            command="echo hi",
            image="evil/image:latest",
            allowed_images=["opencfd/openfoam-default:2406"],
        )

    # 2. Hardened flags + CPU/memory clamping
    out = run_container(
        case_dir=case_dir,
        command="echo hi",
        image="opencfd/openfoam-default:2406",
        run_id="run123456789",
        stage="aero",
        step="mesh",
        cpus=16,
        memory_gb=64,
        max_cpus=4,
        max_memory_gb=8,
        allowed_images=["opencfd/openfoam-default:2406"],
    )
    assert "fake ok" in out
    recorded = args_log.read_text().splitlines()
    for flag in ("--rm", "--init", "--network", "none", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--pids-limit", "--user"):
        assert flag in recorded, recorded
    assert "--cpus=4" in recorded
    assert "--memory=8g" in recorded
    assert "talos-run123456789-aero-mesh" in recorded

    # 3. Missing bind-mount sentinel gives clear error
    monkeypatch.setenv("FAKE_MISSING_SENTINEL", "1")
    with pytest.raises(RuntimeError, match="Docker can't see"):
        run_container(
            case_dir=case_dir,
            command="echo hi",
            image="opencfd/openfoam-default:2406",
            allowed_images=["opencfd/openfoam-default:2406"],
        )
    monkeypatch.delenv("FAKE_MISSING_SENTINEL")

    # 4. Cancellation triggers docker kill
    monkeypatch.setenv("FAKE_SLEEP", "1")
    cancel = threading.Event()

    def trigger_cancel():
        time.sleep(0.3)
        cancel.set()

    t = threading.Thread(target=trigger_cancel, daemon=True)
    t.start()
    with pytest.raises(RunCancelledError):
        run_container(
            case_dir=case_dir,
            command="sleep 10",
            image="opencfd/openfoam-default:2406",
            run_id="cancelrun001",
            stage="aero",
            step="solve",
            cancel=cancel,
        )
    t.join(timeout=2)
    assert kills_log.is_file()
    assert "talos-cancelrun001-aero-solve" in kills_log.read_text()


def test_openfoam_worker_scales_stl_to_meters_keeps_cl_sign_and_writes_lapsim_grid(tmp_path: Path) -> None:
    repo = TalosRepository.init(tmp_path / "repo")
    stl_mm = repo.root / "wing.stl"
    # 500 mm x 1000 mm x 200 mm wing
    tris = [(a * [5, 10, 2], b * [5, 10, 2], c * [5, 10, 2]) for a, b, c in _cube_triangles(100.0)]
    write_binary_stl(stl_mm, tris)

    # Check case generation writes wing.stl scaled to meters (0.5 m x 1.0 m x 0.2 m)
    case_dir = tmp_path / "case"
    meta = generate_openfoam_case(stl_mm, case_dir, {"velocity_ms": 28.0})
    assert meta["freestream_ms"] == 28.0
    assert meta["stl_scale_to_m"] == 0.001
    bmin, bmax = stl_bbox(case_dir / "constant" / "triSurface" / "wing.stl")
    assert np.allclose(bmin, [0.0, 0.0, 0.0], atol=1e-4)
    assert np.allclose(bmax, [0.5, 1.0, 0.2], atol=1e-4)
    assert "startFrom       startTime;" in (case_dir / "system" / "controlDict").read_text()

    # Header-aware coefficient.dat with reordered columns keeps signed Cl
    coeff_file = tmp_path / "coefficient.dat"
    coeff_file.write_text(
        "# Time Cl Cd Cs CmPitch\n"
        + "\n".join(f"{t} -2.150 0.430 0.001 -0.11" for t in range(100, 120))
        + "\n"
    )
    fc = parse_force_coeffs(coeff_file)
    assert abs(fc["cl"] - (-2.15)) < 1e-4
    assert abs(fc["cd"] - 0.43) < 1e-4
    assert abs(fc["l_over_d"] - 5.0) < 1e-2

    # Dry-run worker writes polar with lap-sim grid keys consumed cleanly by compile_aero_map
    polar_path = repo.root / "build" / "polar.json"
    res_path = repo.root / "build" / "residuals.json"
    ctx = WorkerContext(
        repo=repo,
        repo_root=repo.root,
        stage_name="aero",
        profile="cfd",
        regulation_profile="fsae-2026",
        inputs={"mesh": stl_mm},
        input_artifact_ids={},
        outputs={"polar": polar_path, "residuals": res_path},
        params={"dry_run": True, "velocity_ms": 28.0},
    )
    run_openfoam_worker(ctx)
    polar = json.loads(polar_path.read_text())
    assert polar["grid_source"] == "cfd_single_point"
    assert polar["planform_area_m2"] > 0
    assert "cl_grid" in polar and "cd_grid" in polar
    aero_map, map_metrics = compile_aero_map(polar, {"chassis_aero": {}})
    assert len(aero_map["cl_grid"]) == len(polar["ride_heights_mm"])
    assert aero_map["cl_grid"][0][0] < 0
    assert map_metrics["cl"] < 0


def test_dry_run_study_end_to_end_creates_study_branch(tmp_path: Path) -> None:
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    with TestClient(app, base_url="https://talos.test") as client:
        assert client.post("/api/projects", json={"name": "aero-lab"}, headers=WRITE).status_code == 201
        stl = tmp_path / "wing.stl"
        write_binary_stl(stl, _cube_triangles(150.0))
        up = client.post(
            "/api/repos/aero-lab/uploads",
            data={"branch": "main", "message": "Upload STL", "paths[]": ["cad/wing.stl"]},
            files=[("files[]", ("wing.stl", stl.read_bytes(), "model/stl"))],
            headers=WRITE,
        )
        assert up.status_code == 201

        # Real CFD without --allow-docker-workers fails fast with 403
        blocked = client.post(
            "/api/repos/aero-lab/studies",
            json={"rev": "main", "study": {"kind": "stl_cfd", "path": "cad/wing.stl", "dry_run": False}},
            headers=WRITE,
        )
        assert blocked.status_code == 403

        # Dry-run study succeeds and commits results to a new study/* branch
        started = client.post(
            "/api/repos/aero-lab/studies",
            json={
                "rev": "main",
                "study": {"kind": "stl_cfd", "path": "cad/wing.stl", "dry_run": True, "freestream_ms": 30.0},
                "commit": {},
            },
            headers=WRITE,
        )
        assert started.status_code == 202, started.text
        run_id = started.json()["id"]
        study_branch = started.json()["branch"]
        assert study_branch.startswith("study/wing-")

        with client.websocket_connect(f"/ws/repos/aero-lab/runs/{run_id}") as ws:
            while True:
                ev = ws.receive_json()
                if ev["type"] in {"done", "error"}:
                    break
        assert ev["type"] == "done", ev

        # Study branch exists and contains results/cfd/wing/polar.json
        branches = [b["name"] for b in client.get("/api/repos/aero-lab/status").json()["branches"]]
        assert study_branch in branches
        tree_paths = [e["path"] for e in client.get("/api/repos/aero-lab/tree", params={"rev": study_branch}).json()["entries"]]
        assert "results/cfd/wing/polar.json" in tree_paths


@pytest.mark.skipif(os.environ.get("TALOS_DOCKER_TESTS") != "1", reason="Set TALOS_DOCKER_TESTS=1 to run real Docker smoke test.")
def test_real_docker_openfoam_smoke(tmp_path: Path) -> None:
    case_dir = tmp_path / "smoke"
    case_dir.mkdir()
    out = run_container(
        case_dir=case_dir,
        command="blockMesh -help",
        image="opencfd/openfoam-default:2406",
        run_id="smoke01",
        stage="smoke",
        step="help",
        cpus=1,
        memory_gb=2,
        timeout_seconds=60,
    )
    assert "Usage" in out or "blockMesh" in out
