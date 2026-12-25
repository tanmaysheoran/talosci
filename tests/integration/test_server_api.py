"""Integration tests for the FastAPI `talos ui` backend, WebSocket logs, 3D preview & static demo export."""

from __future__ import annotations

import json
from pathlib import Path

import yaml
from fastapi.testclient import TestClient
from plugin_support import missing_components, needs, seed_template
from talos_ci import TalosRepository, __version__, run_pipeline
from talos_ci.server import ServerSettings, create_app, export_static_demo_json


def _seed_two_branch_repo(
    root: Path,
    template: str = "fixture-panel",
    parameter: tuple[str, str, str] = ("panel.yaml", "panel", "tilt_deg"),
) -> TalosRepository:
    repo = seed_template(root, template)
    run_pipeline(repo, actor_id="alice", commit_message="baseline on main")
    repo.branch_create("feat/angle-up")
    repo.checkout("feat/angle-up")
    filename, section, key = parameter
    path = repo.root / "params" / filename
    data = yaml.safe_load(path.read_text())
    data[section][key] = float(data[section][key]) + 6.0
    path.write_text(yaml.safe_dump(data, sort_keys=False))
    run_pipeline(repo, actor_id="bob", commit_message="feat: +6 deg")
    return repo


def _client(repo: TalosRepository, tmp_path: Path) -> tuple[TestClient, str]:
    settings = ServerSettings(initial_project=repo.root, projects_file=tmp_path / "projects.json")
    client = TestClient(create_app(settings))
    return client, client.get("/api/projects").json()["default"]


def test_fastapi_endpoints_3d_preview_ws_and_static_export(fixture_plugin, tmp_path: Path) -> None:
    repo = _seed_two_branch_repo(tmp_path / "repo")
    client, project = _client(repo, tmp_path)
    prefix = f"/api/repos/{project}"
    refs = {"base": "main", "head": "feat/angle-up"}

    assert client.app.version == __version__
    assert client.get("/api/health").json() == {"ok": True}
    assert client.get("/api/status").status_code == 404
    st = client.get(f"{prefix}/status").json()
    assert st["status"]["branch"] == "feat/angle-up"
    assert st["pipeline"]["project"]["regulation_profile"] == "fsae-2026"
    assert st["pipeline"]["stages"] == ["mesh", "load", "score"]
    assert len(st["branches"]) == 2
    assert len(client.get(f"{prefix}/snapshots?limit=20").json()["snapshots"]) >= 2

    r_diff = client.get(f"{prefix}/diff", params={**refs, "heatmap": True, "traces": True})
    assert r_diff.status_code == 200, r_diff.text
    diff = r_diff.json()
    assert diff["mesh_paths"] == ["build/panel.stl"]
    assert diff["panel_score"]["delta"] == 0.36
    assert diff["panel_options"] == {"traces": True, "points": 240}
    mesh_diffs = [f["mesh_diff"] for f in diff["files"] if f.get("mesh_diff")]
    assert len(mesh_diffs) == 1
    assert mesh_diffs[0]["max_dev_mm"] > 1.0
    assert len(mesh_diffs[0]["heatmap_samples"]) > 50

    r_mesh = client.get(
        f"{prefix}/mesh/preview",
        params={"rev": "feat/angle-up", "path": "build/panel.stl", "max_triangles": 150},
    )
    assert r_mesh.status_code == 200
    pm = r_mesh.json()
    assert 100 < pm["preview_triangle_count"] <= 150
    assert len(pm["positions"]) == pm["vertex_count"] * 3
    assert len(pm["normals"]) == pm["vertex_count"] * 3
    assert len(pm["indices"]) == pm["preview_triangle_count"] * 3

    dag = client.get(f"{prefix}/dag", params={"rev": "feat/angle-up"}).json()
    assert [n["id"] for n in dag["nodes"]] == ["mesh", "load", "score"]
    assert len(dag["edges"]) >= 2

    audit = client.get(f"{prefix}/audit").json()
    assert audit["total_derivations"] == 6
    assert audit["by_actor"]["human"]["count"] == 6
    assert audit["total_atr_units"] > 0.0

    r_report = client.get(f"{prefix}/report", params={**refs, "format": "markdown"})
    assert r_report.status_code == 200
    assert "# TalosCI Engineering Review:" in r_report.text
    assert "Hausdorff" in r_report.text
    r_brief = client.get(f"{prefix}/report", params={**refs, "format": "fixture_brief"})
    assert r_brief.text == "# Fixture brief (fixture_brief): main to feat/angle-up\n"

    with client:
        r_run = client.post(f"{prefix}/runs", json={"profile": "fast"}, headers={"X-Talos-Request": "1"})
        assert r_run.status_code == 202
        run_id = r_run.json()["id"]
        with client.websocket_connect(f"/ws/repos/{project}/runs/{run_id}") as ws:
            events = []
            while not events or events[-1]["type"] not in {"done", "error"}:
                events.append(ws.receive_json())
        assert events[-1]["type"] == "done", events
        assert [event["seq"] for event in events] == list(range(len(events)))
        assert client.get(f"{prefix}/runs/{run_id}").json()["report"]["cache_hits"] == 3

    tree = client.get(f"{prefix}/tree", params={"rev": "main"}).json()
    assert "params/panel.yaml" in {item["path"] for item in tree["entries"]}
    file = client.get(f"{prefix}/file", params={"rev": tree["rev"], "path": "params/panel.yaml"})
    assert file.status_code == 200
    assert file.headers["x-talos-kind"] == "yaml"
    assert yaml.safe_load(file.content)["panel"]["tilt_deg"] == 10.0

    demo_out = tmp_path / "demo-bundle.json"
    export_static_demo_json(repo, "main", "feat/angle-up", demo_out, max_preview_triangles=4000)
    bundle = json.loads(demo_out.read_text())
    assert bundle["mode"] == "static_demo"
    assert bundle["report_markdown"].startswith("# TalosCI Engineering Review:")
    assert ("report_fsae_design" in bundle) is not bool(missing_components("aero"))
    for side, ref in refs.items():
        exported = bundle["meshes"]["build/panel.stl"][side]
        assert len(exported["positions"]) > 300
        stored = repo.mesh_preview_at_rev(ref, "build/panel.stl", max_triangles=4000)
        assert exported["positions"] == stored["positions"]
        assert exported["normals"] == stored["normals"]


@needs("aero", "lapsim")
def test_motorsport_diff_reports_and_static_export(tmp_path: Path) -> None:
    repo = _seed_two_branch_repo(
        tmp_path / "repo", "fsae-rear-wing", ("wing.yaml", "flap", "aoa_deg")
    )
    client, project = _client(repo, tmp_path)
    prefix = f"/api/repos/{project}"
    refs = {"base": "main", "head": "feat/angle-up"}
    diff = client.get(f"{prefix}/diff", params={**refs, "heatmap": True, "traces": True}).json()
    assert "build/rear_wing.stl" in diff["mesh_paths"]
    assert diff["aero_delta"]["full_car"]["cl"]["delta"] is not None
    assert len(diff["circuits"]) >= 3
    assert len(diff["traces"]["fsae_autocross"]) > 20
    assert diff["geometry_check"]["head"]["legality_box_mm"]["y"] == [-700.0, 700.0]
    mesh_diffs = [f["mesh_diff"] for f in diff["files"] if f.get("mesh_diff")]
    assert len(mesh_diffs) == 1
    assert mesh_diffs[0]["max_dev_mm"] > 5.0
    assert len(mesh_diffs[0]["heatmap_samples"]) > 100
    dag = client.get(f"{prefix}/dag", params={"rev": "feat/angle-up"}).json()
    assert [n["id"] for n in dag["nodes"]] == ["geometry", "aero", "aero_map", "lap_sim"]

    markdown = client.get(f"{prefix}/report", params={**refs, "format": "markdown"})
    assert "# TalosCI Engineering Review:" in markdown.text
    assert "Hausdorff" in markdown.text
    design = client.get(f"{prefix}/report", params={**refs, "format": "fsae_design"})
    assert design.status_code == 200
    assert "Design Judge Verification Checklist" in design.text

    demo_out = tmp_path / "demo-bundle.json"
    export_static_demo_json(repo, "main", "feat/angle-up", demo_out, max_preview_triangles=4000)
    bundle = json.loads(demo_out.read_text())
    assert "Design Judge Verification Checklist" in bundle["report_fsae_design"]
    assert len(bundle["diff"]["circuits"]) >= 3


def test_local_projects_open_by_path(tmp_path: Path) -> None:
    app = create_app(ServerSettings(projects_file=tmp_path / "projects.json"))
    client = TestClient(app)
    assert client.get("/api/projects").json()["projects"] == []
    for name in ("first", "second"):
        repo = TalosRepository.init(tmp_path / name)
        result = client.post("/api/projects", json={"path": str(repo.root)}, headers={"X-Talos-Request": "1"})
        assert result.status_code == 201
        assert client.get(f"/api/repos/{result.json()['id']}/status").json()["repo_root"] == str(repo.root)
    assert [project["name"] for project in client.get("/api/projects").json()["projects"]] == ["second", "first"]
