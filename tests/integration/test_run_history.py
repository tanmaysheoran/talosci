"""Integration tests for M4: persistent run store, restart recovery, cancellation, batched logs, and outputs."""

from __future__ import annotations

import threading
import time
from pathlib import Path

from fastapi.testclient import TestClient
from preview_payload import read_preview
from talos_ci.server import ServerSettings, create_app
from talos_ci.server.run_store import RunStore
from talos_ci.workers import WorkerContext, WorkerResult

WRITE = {"X-Talos-Request": "1"}


def _app(data_dir: Path):
    return create_app(ServerSettings(data_dir=data_dir))


def test_runs_survive_restart_and_outputs_are_served_uncommitted(
    fixture_plugin, tmp_path: Path
) -> None:
    data = tmp_path / "data"
    with TestClient(_app(data)) as client:
        assert client.post(
            "/api/projects",
            json={"name": "wing", "template": "fixture-panel"},
            headers=WRITE,
        ).status_code == 201

        started = client.post("/api/repos/wing/runs", json={"rev": "main", "profile": "fast"}, headers=WRITE)
        assert started.status_code == 202, started.text
        run_id = started.json()["id"]

        events = []
        with client.websocket_connect(f"/ws/repos/wing/runs/{run_id}") as ws:
            while True:
                ev = ws.receive_json()
                events.append(ev)
                if ev["type"] in {"done", "error"}:
                    break
        assert events[-1]["type"] == "done", events

        from starlette.websockets import WebSocketDisconnect

        last_seq = events[-1]["seq"]
        with client.websocket_connect(f"/ws/repos/wing/runs/{run_id}?after={last_seq}") as ws:
            try:
                ev = ws.receive_json()
                raise AssertionError(f"Unexpected replayed event: {ev}")
            except WebSocketDisconnect:
                assert True

        out_resp = client.get(f"/api/repos/wing/runs/{run_id}/outputs/mesh/mesh")
        assert out_resp.status_code == 200
        assert len(out_resp.content) > 84
        prev_resp = client.get(f"/api/repos/wing/runs/{run_id}/outputs/mesh/mesh/preview")
        assert prev_resp.status_code == 200
        assert prev_resp.json()["original_triangle_count"] > 0
        packed = client.get(
            f"/api/repos/wing/runs/{run_id}/outputs/mesh/mesh/preview",
            params={"format": "binary", "max_triangles": 1_000_000, "original": True},
        )
        assert packed.status_code == 200, packed.text
        preview = read_preview(packed.content)
        assert preview["preview_triangle_count"] == prev_resp.json()["original_triangle_count"]

        log_resp = client.get(f"/api/repos/wing/runs/{run_id}/log")
        assert log_resp.status_code == 200
        assert "Pipeline run completed" in log_resp.text

    with TestClient(_app(data)) as restarted:
        listed = restarted.get("/api/repos/wing/runs").json()["runs"]
        assert any(r["id"] == run_id and r["state"] == "completed" for r in listed)
        detail = restarted.get(f"/api/repos/wing/runs/{run_id}").json()
        assert detail["state"] == "completed"
        assert detail["config"] is not None
        assert detail["request"]["profile"] == "fast"
        assert detail["report"]["passed"] is True


def test_stale_running_rows_recovered_as_interrupted(fixture_plugin, tmp_path: Path) -> None:
    data = tmp_path / "data"
    with TestClient(_app(data)) as client:
        assert client.post("/api/projects", json={"name": "wing", "template": "fixture-panel"}, headers=WRITE).status_code == 201

    repo_root = data / "repos" / "wing"
    store = RunStore(repo_root)
    store.create_run(run_id="crashed-run-1", profile="fast", actor="local")
    store.update_run("crashed-run-1", state="running")

    with TestClient(_app(data)) as client:
        rec = client.get("/api/repos/wing/runs/crashed-run-1").json()
        assert rec["state"] == "interrupted"
        assert "restarted" in (rec["error"] or "").lower()


def test_cancel_running_job_and_batched_worker_logs(
    fixture_plugin, tmp_path: Path, monkeypatch
) -> None:
    data = tmp_path / "data"
    entered = threading.Event()
    release = threading.Event()

    def slow_worker(ctx: WorkerContext) -> WorkerResult:
        if ctx.runtime:
            for i in range(6):
                ctx.runtime.log(f"worker log line {i}")
        entered.set()
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline:
            if ctx.runtime and ctx.runtime.cancel.is_set():
                return WorkerResult(
                    metrics={},
                    solver_name="fake",
                    solver_version="0.1",
                    solver_digest="fake:v1",
                )
            if release.is_set():
                break
            time.sleep(0.02)
        return WorkerResult(
            metrics={},
            solver_name="fake",
            solver_version="0.1",
            solver_digest="fake:v1",
        )

    monkeypatch.setattr("talos_ci.pipeline.runner.load_worker_fn", lambda _name: slow_worker)

    with TestClient(_app(data)) as client:
        assert client.post("/api/projects", json={"name": "wing", "template": "fixture-panel"}, headers=WRITE).status_code == 201
        started = client.post("/api/repos/wing/runs", json={"rev": "main", "profile": "fast"}, headers=WRITE)
        assert started.status_code == 202
        run_id = started.json()["id"]

        assert entered.wait(timeout=5.0), "slow worker did not start in time"
        cancelled = client.post(f"/api/repos/wing/runs/{run_id}/cancel", json={}, headers=WRITE)
        assert cancelled.status_code == 200, cancelled.text

        events = []
        with client.websocket_connect(f"/ws/repos/wing/runs/{run_id}") as ws:
            while True:
                ev = ws.receive_json()
                events.append(ev)
                if ev["type"] in {"done", "error"}:
                    break

        assert events[-1]["type"] == "error"
        assert events[-1]["meta"].get("reason") == "cancelled"
        assert any(ev["type"] == "output" and "worker log line 0" in ev["message"] for ev in events)

        final = client.get(f"/api/repos/wing/runs/{run_id}").json()
        assert final["state"] == "cancelled"

        log_text = client.get(f"/api/repos/wing/runs/{run_id}/log").text
        assert "worker log line 5" in log_text
