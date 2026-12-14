"""Integration tests for the FastAPI `talos ui` backend, WebSocket logs, 3D preview & static demo export."""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import yaml
from fastapi.testclient import TestClient
from talos_ci import TalosRepository, run_pipeline
from talos_ci.server import create_app, export_static_demo_json

EXAMPLES_DIR = Path(__file__).resolve().parents[2] / "assets" / "examples"


def _seed_two_branch_repo(tmp_path: Path, example: str = "fsae-rear-wing") -> TalosRepository:
    src = EXAMPLES_DIR / example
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
        actor_id="alice",
        commit_message="baseline wing on main",
    )

    repo.branch_create("feat/flap-up")
    repo.checkout("feat/flap-up")
    wing_path = tmp_path / "params" / "wing.yaml"
    wing = yaml.safe_load(wing_path.read_text())
    wing["flap"]["aoa_deg"] = float(wing["flap"]["aoa_deg"]) + 6.0
    wing_path.write_text(yaml.safe_dump(wing, sort_keys=False))

    run_pipeline(
        repo,
        profile="fast",
        actor_type="human",
        actor_id="bob",
        commit_message="feat: +6 deg flap angle",
    )
    return repo


def test_fastapi_endpoints_3d_preview_ws_and_static_export(tmp_path: Path) -> None:
    repo = _seed_two_branch_repo(tmp_path)
    app = create_app(repo.root)
    client = TestClient(app)

    # 1. Health & Status
    r_health = client.get("/api/health")
    assert r_health.status_code == 200
    assert r_health.json()["ok"] is True

    r_status = client.get("/api/status")
    assert r_status.status_code == 200
    st = r_status.json()
    assert st["status"]["branch"] == "feat/flap-up"
    assert st["pipeline"]["project"]["regulation_profile"] == "fsae-2026"
    assert len(st["branches"]) == 2

    # 2. Snapshots
    r_snaps = client.get("/api/snapshots?limit=20")
    assert r_snaps.status_code == 200
    snaps = r_snaps.json()["snapshots"]
    assert len(snaps) >= 2

    # 3. Enriched Diff (YAML % + 3D Hausdorff heatmap + aero + circuits + aligned traces + gates)
    r_diff = client.get("/api/diff?base=main&head=feat/flap-up&heatmap=true&traces=true")
    assert r_diff.status_code == 200
    diff = r_diff.json()
    assert "build/rear_wing.stl" in diff["mesh_paths"]
    assert diff["aero_delta"]["full_car"]["cl"]["delta"] is not None
    assert len(diff["circuits"]) >= 3
    assert "fsae_autocross" in diff["traces"]
    assert len(diff["traces"]["fsae_autocross"]) > 20
    assert diff["geometry_check"]["head"]["legality_box_mm"]["y"] == [-700.0, 700.0]

    mesh_diffs = [f["mesh_diff"] for f in diff["files"] if f.get("mesh_diff")]
    assert len(mesh_diffs) == 1
    assert mesh_diffs[0]["max_dev_mm"] > 5.0
    assert len(mesh_diffs[0]["heatmap_samples"]) > 100

    # 4. Interactive 3D WebGL Mesh Preview directly from mesh-cells-v1 GEOM cells
    r_mesh = client.get(
        "/api/mesh/preview?rev=feat/flap-up&path=build/rear_wing.stl&max_triangles=4000"
    )
    assert r_mesh.status_code == 200
    pm = r_mesh.json()
    assert pm["preview_triangle_count"] > 100
    assert pm["preview_triangle_count"] <= 4000
    assert len(pm["positions"]) == pm["vertex_count"] * 3
    assert len(pm["normals"]) == pm["vertex_count"] * 3
    assert len(pm["indices"]) == pm["preview_triangle_count"] * 3

    # 5. DAG View
    r_dag = client.get("/api/dag?rev=feat/flap-up")
    assert r_dag.status_code == 200
    dag = r_dag.json()
    assert [n["id"] for n in dag["nodes"]] == ["geometry", "aero", "aero_map", "lap_sim"]
    assert len(dag["edges"]) >= 3

    # 6. Audit Ledger
    r_audit = client.get("/api/audit")
    assert r_audit.status_code == 200
    audit = r_audit.json()
    assert audit["total_derivations"] >= 8
    assert audit["by_actor"]["human"]["count"] >= 8
    assert audit["total_atr_units"] > 0.0

    # 7. Markdown & FSAE Design Reports
    r_rep_md = client.get("/api/report?base=main&head=feat/flap-up&format=markdown")
    assert r_rep_md.status_code == 200
    assert "# TalosCI Engineering Review:" in r_rep_md.text
    assert "Hausdorff" in r_rep_md.text

    r_rep_fsae = client.get("/api/report?base=main&head=feat/flap-up&format=fsae_design")
    assert r_rep_fsae.status_code == 200
    assert "Design Judge Verification Checklist" in r_rep_fsae.text

    # 8. Live Pipeline Trigger + WebSocket Log Stream
    with client.websocket_connect("/ws/logs") as ws:
        r_run = client.post("/api/run", json={"profile": "fast"})
        assert r_run.status_code == 200
        run_data = r_run.json()
        assert run_data["cache_hits"] == 4
        # Should receive streamed log messages over WebSocket
        first_event = ws.receive_json()
        assert "message" in first_event

    # 9. Static Read-Only Demo Exporter (with real interactive 3D meshes!)
    demo_out = tmp_path / "demo-bundle.json"
    export_static_demo_json(repo, "main", "feat/flap-up", demo_out, max_preview_triangles=4000)
    bundle = json.loads(demo_out.read_text())
    assert bundle["mode"] == "static_demo"
    assert "build/rear_wing.stl" in bundle["meshes"]
    assert len(bundle["meshes"]["build/rear_wing.stl"]["base"]["positions"]) > 300
    assert len(bundle["meshes"]["build/rear_wing.stl"]["head"]["positions"]) > 300
    assert len(bundle["diff"]["circuits"]) >= 3
