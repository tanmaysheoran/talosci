"""Tests for P2: native STEP CAD ingestion, cached tessellation, assembly parts, geometry worker & CFD studies."""

from __future__ import annotations

from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from plugin_support import missing_components, needs
from talos_ci import TalosRepository
from talos_ci.cad_tools import (
    cad_capabilities,
    make_step_box_bytes,
    tessellate_step_bytes,
)
from talos_ci.server import ServerSettings, create_app
from talos_ci.workers import WorkerContext

WRITE = {"X-Talos-Request": "1"}


def test_step_tessellation_produces_mm_stl_and_named_parts(tmp_path: Path) -> None:
    cap = cad_capabilities()
    assert cap["step_enabled"] is True
    assert cap["backend"] == "cascadio"

    step_bytes = make_step_box_bytes("RearWingMainplane", 0.0, -500.0, 500.0, 300.0, 500.0, 700.0)
    out_dir = tmp_path / "tess"
    manifest = tessellate_step_bytes(step_bytes, out_dir, filename="wing.step", quality="standard")
    assert manifest["cad_format"] == "step"
    assert manifest["part_count"] == 1
    assert manifest["parts"][0]["name"] == "RearWingMainplane"
    assert manifest["parts"][0]["watertight"] is True
    assert manifest["bbox_min_mm"][0] == pytest.approx(0.0, abs=0.1)
    assert manifest["bbox_max_mm"][0] == pytest.approx(300.0, abs=0.1)
    assert manifest["bbox_min_mm"][1] == pytest.approx(-500.0, abs=0.1)
    assert manifest["bbox_max_mm"][1] == pytest.approx(500.0, abs=0.1)
    assert (out_dir / "combined.stl").is_file()
    assert (out_dir / manifest["parts"][0]["stl_file"]).is_file()


def test_step_upload_analysis_preview_and_export_stl(tmp_path: Path) -> None:
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    step_bytes = make_step_box_bytes("WingAssembly", 0.0, -400.0, 550.0, 280.0, 400.0, 720.0)

    with TestClient(app, base_url="https://talos.test") as client:
        sess = client.get("/api/session").json()
        assert sess["capabilities"]["cad"]["step_enabled"] is True

        assert client.post("/api/projects", json={"name": "step-lab"}, headers=WRITE).status_code == 201
        up = client.post(
            "/api/repos/step-lab/uploads",
            data={"branch": "main", "message": "Upload STEP CAD", "paths[]": ["cad/wing.step"]},
            files=[("files[]", ("wing.step", step_bytes, "model/step"))],
            headers=WRITE,
        )
        assert up.status_code == 201, up.text
        parent_snap = up.json()["snapshot_id"]

        analysis = client.get(
            "/api/repos/step-lab/models/analysis",
            params={"rev": "main", "path": "cad/wing.step", "quality": "standard"},
        )
        assert analysis.status_code == 200, analysis.text
        data = analysis.json()
        assert data["cad_format"] == "step"
        assert data["mesh"]["triangle_count"] >= 12
        assert data["mesh"]["watertight"] is True
        assert data["dimensions"]["chord_mm"] == pytest.approx(280.0, abs=0.2)
        assert data["dimensions"]["span_mm"] == pytest.approx(800.0, abs=0.2)
        if missing_components("aero"):
            assert data["legality"] is None
        else:
            assert data["legality"]["compliant"] is True
        assert data["cfd"]["ready"] is True
        assert len(data["parts"]) == 1
        part_id = data["parts"][0]["id"]

        prev_all = client.get(
            "/api/repos/step-lab/mesh/preview",
            params={"rev": "main", "path": "cad/wing.step"},
        )
        assert prev_all.status_code == 200
        assert prev_all.json()["preview_triangle_count"] >= 12

        prev_part = client.get(
            "/api/repos/step-lab/mesh/preview",
            params={"rev": "main", "path": "cad/wing.step", "part": part_id},
        )
        assert prev_part.status_code == 200
        assert prev_part.json()["preview_triangle_count"] >= 12

        exp = client.post(
            "/api/repos/step-lab/models/export-stl",
            json={"branch": "main", "parent": parent_snap, "path": "cad/wing.step", "quality": "standard"},
            headers=WRITE,
        )
        assert exp.status_code == 201, exp.text
        assert exp.json()["path"] == "cad/wing.stl"


@needs("openfoam")
def test_step_model_runs_a_cfd_study(tmp_path: Path) -> None:
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    step_bytes = make_step_box_bytes("WingAssembly", 0.0, -400.0, 550.0, 280.0, 400.0, 720.0)
    with TestClient(app, base_url="https://talos.test") as client:
        assert client.post("/api/projects", json={"name": "step-lab"}, headers=WRITE).status_code == 201
        up = client.post(
            "/api/repos/step-lab/uploads",
            data={"branch": "main", "message": "Upload STEP CAD", "paths[]": ["cad/wing.step"]},
            files=[("files[]", ("wing.step", step_bytes, "model/step"))],
            headers=WRITE,
        )
        assert up.status_code == 201, up.text
        study = client.post(
            "/api/repos/step-lab/studies",
            json={
                "rev": "main",
                "study": {"kind": "stl_cfd", "path": "cad/wing.step", "dry_run": True},
            },
            headers=WRITE,
        )
        assert study.status_code == 202, study.text
        run_id = study.json()["id"]
        with client.websocket_connect(f"/ws/repos/step-lab/runs/{run_id}") as ws:
            while True:
                ev = ws.receive_json()
                if ev["type"] in {"done", "error"}:
                    break
        assert ev["type"] == "done", ev


@needs("aero")
def test_geometry_worker_accepts_step_input(tmp_path: Path) -> None:
    from talos_ci.workers.geometry import run_geometry_worker

    repo = TalosRepository.init(tmp_path / "repo")
    step_path = repo.root / "cad" / "wing.step"
    step_path.parent.mkdir(parents=True)
    step_path.write_bytes(make_step_box_bytes("Wing", 0.0, -300.0, 500.0, 250.0, 300.0, 650.0))

    mesh_out = repo.root / "build" / "wing.stl"
    report_out = repo.root / "build" / "geom.json"
    ctx = WorkerContext(
        repo=repo,
        repo_root=repo.root,
        stage_name="geometry",
        profile="fast",
        regulation_profile="fsae-2026",
        inputs={"cad": step_path},
        input_artifact_ids={},
        outputs={"mesh": mesh_out, "report": report_out},
        params={"tessellation_quality": "standard"},
    )
    res = run_geometry_worker(ctx)
    assert mesh_out.is_file()
    assert res.metrics["watertight"] is True
    assert res.metrics["legality_violations"] == 0
    assert res.metrics["triangle_count"] >= 12
