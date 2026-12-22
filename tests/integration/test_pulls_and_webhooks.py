"""Tests for P3: Pull Requests, review approvals, 3D-pinned comments, auto-CI, and webhooks."""

from __future__ import annotations

import hashlib
import hmac
import http.server
import json
import threading
import time
from pathlib import Path

from fastapi.testclient import TestClient
from talos_ci.server import ServerSettings, create_app
from talos_ci.server.webhooks import format_webhook_payload, validate_webhook_url

WRITE = {"X-Talos-Request": "1"}


def _start_webhook_sink():
    received: list[dict] = []

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length)
            received.append(
                {
                    "path": self.path,
                    "headers": {k.lower(): v for k, v in self.headers.items()},
                    "raw": raw,
                    "json": json.loads(raw.decode("utf-8")),
                }
            )
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"ok":true}')

        def log_message(self, _format, *_args):
            return

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{port}/hook", received


def test_webhook_validation_and_provider_payloads() -> None:
    assert validate_webhook_url("https://discord.com/api/webhooks/1/abc").startswith("https://")
    for bad in ("ftp://example.com/hook", "http://169.254.169.254/latest/meta-data", "not-a-url"):
        try:
            validate_webhook_url(bad)
            raise AssertionError(f"Expected ValueError for {bad}")
        except ValueError:
            pass

    disc = format_webhook_payload("discord", "demo", "run.completed", {"summary": "OK", "fields": {"Cl": "-1.5"}})
    assert "embeds" in disc and disc["embeds"][0]["title"] == "demo · run.completed"
    slk = format_webhook_payload("slack", "demo", "pr.merged", {"summary": "Merged", "fields": {"PR": "#1"}})
    assert "blocks" in slk and "pr.merged" in slk["text"]


def test_pull_request_lifecycle_policy_3d_pins_auto_ci_and_hmac_webhook(
    fixture_plugin, tmp_path: Path
) -> None:
    sink_server, sink_url, received = _start_webhook_sink()
    try:
        app = create_app(ServerSettings(data_dir=tmp_path / "data"))
        with TestClient(app, base_url="https://talos.test") as client:
            r = client.post(
                "/api/projects",
                json={"name": "fsae-pr", "template": "fixture-panel"},
                headers=WRITE,
            )
            assert r.status_code == 201, r.text

            pol = client.put(
                "/api/repos/fsae-pr/settings/collab",
                json={
                    "auto_ci_on_pr": True,
                    "auto_ci_profile": "fast",
                    "require_passing_gates": True,
                    "required_approvals": 1,
                },
                headers=WRITE,
            )
            assert pol.status_code == 200
            assert pol.json()["policy"]["required_approvals"] == 1

            secret = "super-secret-key"
            wh = client.post(
                "/api/repos/fsae-pr/webhooks",
                json={"url": sink_url, "provider": "generic", "secret": secret},
                headers=WRITE,
            )
            assert wh.status_code == 201, wh.text
            wh_id = wh.json()["webhook"]["id"]

            ping = client.post(f"/api/repos/fsae-pr/webhooks/{wh_id}/test", json={}, headers=WRITE)
            assert ping.status_code == 200
            assert ping.json()["delivery"]["ok"] is True
            assert len(received) == 1
            sig_expected = "sha256=" + hmac.new(secret.encode(), received[0]["raw"], hashlib.sha256).hexdigest()
            assert received[0]["headers"]["x-talos-signature-256"] == sig_expected
            assert received[0]["headers"]["x-talos-event"] == "ping"

            status = client.get("/api/repos/fsae-pr/status").json()
            main_tip = next(b["target"] for b in status["branches"] if b["name"] == "main")
            assert client.post(
                "/api/repos/fsae-pr/branches",
                json={"name": "feat/flap-tune", "start": main_tip},
                headers=WRITE,
            ).status_code == 201

            commit = client.post(
                "/api/repos/fsae-pr/commits",
                json={
                    "branch": "feat/flap-tune",
                    "parent": main_tip,
                    "changes": [{"path": "NOTES.md", "text": "# Flap tune\nIncreased AoA.\n"}],
                    "message": "Document flap tuning",
                },
                headers=WRITE,
            )
            assert commit.status_code == 201

            pr_resp = client.post(
                "/api/repos/fsae-pr/pulls",
                json={
                    "title": "Flap AoA tuning",
                    "description": "Ready for aero lead review.",
                    "source_branch": "feat/flap-tune",
                    "target_branch": "main",
                },
                headers=WRITE,
            )
            assert pr_resp.status_code == 201, pr_resp.text
            pr = pr_resp.json()
            pr_num = pr["number"]
            assert pr["latest_run_id"] is not None

            with client.websocket_connect(f"/ws/repos/fsae-pr/runs/{pr['latest_run_id']}") as ws:
                while True:
                    ev = ws.receive_json()
                    if ev["type"] in {"done", "error"}:
                        break
            assert ev["type"] == "done", ev

            c_resp = client.post(
                f"/api/repos/fsae-pr/pulls/{pr_num}/comments",
                json={
                    "body": "Check suction peak near endplate slot.",
                    "path": "build/panel.stl",
                    "anchor": {"kind": "3d", "point_mm": [240.0, 0.0, 620.0]},
                },
                headers=WRITE,
            )
            assert c_resp.status_code == 201
            assert c_resp.json()["comment"]["anchor"]["point_mm"] == [240.0, 0.0, 620.0]

            blocked = client.post(
                f"/api/repos/fsae-pr/pulls/{pr_num}/merge",
                json={"admin_override": False},
                headers=WRITE,
            )
            assert blocked.status_code == 409
            assert "approval" in blocked.json()["detail"].lower()

            rev_resp = client.post(
                f"/api/repos/fsae-pr/pulls/{pr_num}/reviews",
                json={"state": "approved", "body": "Looks great."},
                headers=WRITE,
            )
            assert rev_resp.status_code == 201
            assert rev_resp.json()["pull"]["mergeable"] is True

            merged = client.post(
                f"/api/repos/fsae-pr/pulls/{pr_num}/merge",
                json={"admin_override": False},
                headers=WRITE,
            )
            assert merged.status_code == 200, merged.text
            assert merged.json()["pull"]["state"] == "merged"

            entries = [
                e["path"]
                for e in client.get("/api/repos/fsae-pr/tree", params={"rev": "main"}).json()["entries"]
            ]
            assert "NOTES.md" in entries

            deadline = time.monotonic() + 3.0
            while time.monotonic() < deadline:
                ev_types = {item["headers"].get("x-talos-event") for item in received}
                if {"ping", "pr.opened", "pr.merged"}.issubset(ev_types):
                    break
                time.sleep(0.05)
            ev_types = {item["headers"].get("x-talos-event") for item in received}
            assert "pr.opened" in ev_types
            assert "pr.merged" in ev_types
    finally:
        sink_server.shutdown()
        sink_server.server_close()


def test_approval_stays_with_reviewed_snapshot(tmp_path):
    from talos_ci.server.collab_store import CollabStore

    store = CollabStore(tmp_path)
    pr = store.create_pr(
        title="Validate wing", description="", author="author",
        source_branch="experiment", target_branch="main",
        head_snapshot="original", base_snapshot="base",
    )
    number = pr["number"]
    store.add_review(number, reviewer="reviewer", state="approved", snapshot_id="original")
    store.update_pr(number, head_snapshot="replacement")
    assert store.review_summary(number, "replacement")["approval_count"] == 0
    assert store.review_summary(number, "original")["approval_count"] == 1
