from pathlib import Path
from threading import Barrier

from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.remote import clone_remote, push_remote
from talos_ci.server import ServerSettings, create_app
from test_server_api import _seed_two_branch_repo

WRITE = {"X-Talos-Request": "1"}


def create_server(tmp_path: Path) -> TestClient:
    app = create_app(ServerSettings(data_dir=tmp_path / "data", accounts_enabled=True))
    app.state.accounts.add_user("maintainer", "a safe password", admin=True)
    app.state.accounts.add_user("reader", "another password")
    return TestClient(app, base_url="https://talos.test")


def login(client: TestClient, user: str, password: str) -> None:
    response = client.post("/api/session", json={"username": user, "password": password}, headers=WRITE)
    assert response.status_code == 200
    assert "HttpOnly" in response.headers["set-cookie"]
    assert "Secure" in response.headers["set-cookie"]


def test_standalone_can_start_with_an_empty_or_seeded_project(fixture_plugin, tmp_path: Path):
    data = tmp_path / "data"
    with TestClient(create_app(ServerSettings(data_dir=data))) as client:
        session = client.get("/api/session")
        assert session.status_code == 200
        assert session.json()["mode"] == "standalone"
        assert "set-cookie" not in session.headers
        assert client.get("/api/admin/users").status_code == 404
        assert not (data / "server.sqlite").exists()
        assert client.post("/api/projects", json={"path": str(tmp_path)}, headers=WRITE).status_code == 403
        assert client.post(
            "/api/projects", json={"name": "wing"}, headers={"Authorization": "Bearer ignored"}
        ).status_code == 403
        assert client.post(
            "/api/projects", json={"name": "wing"},
            headers={**WRITE, "Origin": "https://another.example"},
        ).status_code == 403

        response = client.post("/api/projects", json={"name": "wing"}, headers=WRITE)
        assert response.status_code == 201, response.text
        tree_path = "/api/repos/wing/tree"
        for ref in ("HEAD", "main", "refs/heads/main"):
            assert client.get(tree_path, params={"rev": ref}).json() == {"rev": None, "entries": []}
        assert client.get(tree_path, params={"rev": "nope"}).status_code == 404
        assert client.post("/api/repos/wing/runs", json={}, headers=WRITE).status_code == 409
        first = client.post("/api/repos/wing/commits", json={
            "branch": "main", "parent": None, "message": "Start project",
            "changes": [{"path": "README.md", "text": "# First snapshot\n"}],
        }, headers=WRITE)
        assert first.status_code == 201, first.text
        assert client.get(tree_path).json()["rev"] == first.json()["snapshot_id"]

        seeded = client.post("/api/projects", json={
            "name": "starter", "template": "fixture-panel",
        }, headers=WRITE)
        assert seeded.status_code == 201, seeded.text
        response = client.get("/api/repos/starter/file", params={"path": "params/panel.yaml"})
        assert response.status_code == 200
        assert b"tilt_deg" in response.content
        run = client.post("/api/repos/starter/runs", json={"rev": "main"}, headers=WRITE)
        assert run.status_code == 202, run.text
        run_id = run.json()["id"]
        with client.websocket_connect(f"/ws/repos/starter/runs/{run_id}") as stream:
            event = stream.receive_json()
            while event["type"] not in {"done", "error"}:
                event = stream.receive_json()
        assert event["type"] == "done", event
        assert not (data / "repos/starter/build").exists()


def test_hosted_auth_roles_and_project_scope(tmp_path: Path):
    client = create_server(tmp_path)
    assert client.get("/api/health").status_code == 200
    for endpoint in ("/api/session", "/api/projects", "/api/repos/wing/tree", "/api/admin/users", "/v1/repos/wing/refs"):
        assert client.get(endpoint).status_code == 401
    login(client, "maintainer", "a safe password")
    assert client.post("/api/projects", json={"name": "wing"}).status_code == 403
    assert client.post("/api/projects", json={"path": str(tmp_path)}, headers=WRITE).status_code == 403
    assert client.post("/api/projects", json={"name": "wing"}, headers=WRITE).status_code == 201
    grant = client.put("/api/admin/repos/wing/members", json={"username": "reader", "role": "read"}, headers=WRITE)
    assert grant.status_code == 200
    assert client.delete("/api/session", headers=WRITE).status_code == 200
    login(client, "reader", "another password")
    assert client.get("/api/repos/wing/status").status_code == 200
    assert client.get("/api/repos/secret/status").status_code == 403
    assert client.get("/api/admin/users").status_code == 403
    assert client.post("/api/repos/wing/runs", json={}, headers=WRITE).status_code == 403
    compute = "/api/repos/wing/settings/compute"
    assert client.get(compute).status_code == 403
    settings = {"gpu": True, "ugrid": True, "polymesh_delta": False, "backend": "vulkan"}
    assert client.put(compute, json=settings, headers=WRITE).status_code == 403


def test_http_sync_round_trip_and_compare_and_swap(tmp_path: Path, monkeypatch):
    client = create_server(tmp_path)
    login(client, "maintainer", "a safe password")
    assert client.post("/api/projects", json={"name": "wing"}, headers=WRITE).status_code == 201
    token = client.post("/api/admin/tokens", json={"label": "sync test"}, headers=WRITE).json()["token"]
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {"https://talos.test": token})
    repo = TalosRepository.init(tmp_path / "source")
    (repo.root / "profile.yaml").write_text("angle: 8\n")
    repo.add(["profile.yaml"])
    first = repo.commit("initial")
    remote = "https://talos.test/wing"
    result = push_remote(repo, remote, s3_client=client)
    assert result["snapshot_id"] == first
    assert result["chunks_transferred"] == 1
    assert push_remote(repo, remote, s3_client=client)["chunks_skipped"] == 1
    conflict = client.put("/v1/repos/wing/refs", json={"branch": "main", "expected_old": None, "new": first}, headers=WRITE)
    assert conflict.status_code == 409
    cloned, result = clone_remote(remote, tmp_path / "clone", s3_client=client)
    assert result["snapshot_id"] == first
    assert (cloned.root / "profile.yaml").read_text() == "angle: 8\n"


def test_workbench_commits_reject_stale_parents_and_merge(tmp_path: Path):
    client = create_server(tmp_path)
    login(client, "maintainer", "a safe password")
    repo = TalosRepository.init(tmp_path / "data" / "repos" / "wing")
    (repo.root / "profile.yaml").write_text("angle: 8\n")
    repo.add(["profile.yaml"])
    first = repo.commit("initial")

    assert client.post("/api/repos/wing/branches", json={"name": "feature", "start": "main"}, headers=WRITE).status_code == 201
    changes = {"branch": "feature", "parent": first, "changes": [{"path": "profile.yaml", "text": "angle: 10\n"}], "message": "More wing"}
    response = client.post("/api/repos/wing/commits", json=changes, headers=WRITE)
    assert response.status_code == 201, response.text
    new = response.json()["snapshot_id"]
    assert repo.get_snapshot(new)["snapshot"]["author"] == "maintainer"
    assert client.post("/api/repos/wing/commits", json=changes, headers=WRITE).status_code == 409
    assert repo.read_snapshot_file("feature", "profile.yaml") == b"angle: 10\n"
    assert (repo.root / "profile.yaml").read_bytes() == b"angle: 8\n"
    merged = client.post("/api/repos/wing/merge", json={"branch": "main", "source": "feature"}, headers=WRITE)
    assert merged.status_code == 200, merged.text
    assert repo.get_snapshot("main")["id"] == new
    assert repo.audit_verify()["valid"]


def test_concurrent_jobs_use_private_workspaces_and_share_ledger(
    fixture_plugin, tmp_path: Path, monkeypatch
):
    repo = _seed_two_branch_repo(tmp_path / "data" / "repos" / "wing")
    from talos_ci.server import runs

    execute = runs.run_pipeline
    barrier = Barrier(2, timeout=8)
    roots = []

    def concurrent(scratch, **options):
        roots.append(scratch.root)
        barrier.wait()
        return execute(scratch, **options)

    monkeypatch.setattr(runs, "run_pipeline", concurrent)
    client = create_server(tmp_path)
    login(client, "maintainer", "a safe password")
    with client:
        results = [client.post("/api/repos/wing/runs", json={"rev": ref}, headers=WRITE)
                   for ref in ("main", "feat/angle-up")]
        assert all(result.status_code == 202 for result in results), [result.text for result in results]
        for result in results:
            run_id = result.json()["id"]
            with client.websocket_connect(f"wss://talos.test/ws/repos/wing/runs/{run_id}") as ws:
                events = []
                while not events or events[-1]["type"] not in {"done", "error"}:
                    events.append(ws.receive_json())
            assert events[-1]["type"] == "done", events
            stages = [event for event in events if event["meta"].get("stage") == "mesh"]
            assert [event["type"] for event in stages[:2]] == ["stage_started", "cache_hit"]
    assert len(set(roots)) == 2
    assert all(path != repo.root and not path.exists() for path in roots)
    assert repo.audit_verify()["valid"]
    assert any(entry["actor_id"] == "maintainer" for entry in repo.audit_summary()["recent_events"])

    quota = client.put("/api/admin/usage", json={"scope": "repo", "name": "wing", "atr_units": 0}, headers=WRITE)
    assert quota.status_code == 200
    assert client.post("/api/repos/wing/runs", json={"rev": "main"}, headers=WRITE).status_code == 409


def test_conflict_resolution_uses_the_selected_snapshot(tmp_path: Path):
    client = create_server(tmp_path)
    login(client, "maintainer", "a safe password")
    repo = TalosRepository.init(tmp_path / "data" / "repos" / "wing")
    (repo.root / "profile.yaml").write_text("angle: 8\n")
    repo.add(["profile.yaml"])
    parent = repo.commit("initial")
    prefix = "/api/repos/wing"
    assert client.post(f"{prefix}/branches", json={"name": "feature"}, headers=WRITE).status_code == 201
    for branch, angle in (("main", 9), ("feature", 10)):
        response = client.post(f"{prefix}/commits", json={
            "branch": branch, "parent": parent, "message": f"Set angle to {angle}",
            "changes": [{"path": "profile.yaml", "text": f"angle: {angle}\n"}],
        }, headers=WRITE)
        assert response.status_code == 201, response.text
    pending = client.post(f"{prefix}/merge", json={"branch": "main", "source": "feature"}, headers=WRITE)
    assert pending.json()["status"] == "conflict", pending.text
    assert client.put(f"{prefix}/merge?branch=main", headers=WRITE).status_code == 409
    resolved = client.post(f"{prefix}/resolve", json={
        "branch": "main", "path": "profile.yaml", "side": "theirs",
    }, headers=WRITE)
    assert resolved.json()["conflicts"] == [], resolved.text
    complete = client.put(f"{prefix}/merge?branch=main", headers=WRITE)
    assert complete.status_code == 200, complete.text
    assert repo.read_snapshot_file("main", "profile.yaml") == b"angle: 10\n"


def test_hosted_manual_conflict_squash_branch_guard_and_rewrite_warning(tmp_path: Path):
    client = create_server(tmp_path)
    login(client, "maintainer", "a safe password")
    repo = TalosRepository.init(tmp_path / "data" / "repos" / "wing")
    (repo.root / "notes.txt").write_text("line1\nbase\nline3\n")
    (repo.root / "drop.txt").write_text("orig\n")
    repo.add(["notes.txt", "drop.txt"])
    base = repo.commit("initial")
    prefix = "/api/repos/wing"
    assert client.post(f"{prefix}/branches", json={"name": "feat"}, headers=WRITE).status_code == 201
    assert client.post(f"{prefix}/commits", json={
        "branch": "main", "parent": base, "message": "Main edits",
        "changes": [
            {"path": "notes.txt", "text": "line1\nmain\nline3\n"},
            {"path": "drop.txt", "text": None},
        ],
    }, headers=WRITE).status_code == 201
    assert client.post(f"{prefix}/commits", json={
        "branch": "feat", "parent": base, "message": "Feat edits",
        "changes": [
            {"path": "notes.txt", "text": "line1\nfeat\nline3\n"},
            {"path": "drop.txt", "text": "feat-kept\n"},
        ],
    }, headers=WRITE).status_code == 201

    pending = client.post(
        f"{prefix}/merge",
        json={"branch": "main", "source": "feat", "strategy": "squash"},
        headers=WRITE,
    )
    assert pending.status_code == 200 and pending.json()["status"] == "conflict"
    conflicts = {c["path"]: c for c in pending.json()["conflicts"]}
    assert "<<<<<<<" in (conflicts["notes.txt"].get("text") or "")

    blocked_del = client.delete(f"{prefix}/branches?name=feat", headers=WRITE)
    assert blocked_del.status_code == 409

    r1 = client.post(
        f"{prefix}/resolve",
        json={"branch": "main", "path": "notes.txt", "side": "manual", "text": "line1\nboth\nline3\n"},
        headers=WRITE,
    )
    assert r1.status_code == 200, r1.text
    r2 = client.post(
        f"{prefix}/resolve",
        json={"branch": "main", "path": "drop.txt", "side": "manual", "text": "manual-drop\n"},
        headers=WRITE,
    )
    assert r2.status_code == 200 and r2.json()["conflicts"] == [], r2.text

    done = client.put(f"{prefix}/merge?branch=main", headers=WRITE)
    assert done.status_code == 200, done.text
    head_snap = repo.get_snapshot("main")["snapshot"]
    assert head_snap["message"].startswith("Squash")
    assert len(head_snap["parents"]) == 1
    assert repo.read_snapshot_file("main", "notes.txt") == b"line1\nboth\nline3\n"
    assert repo.read_snapshot_file("main", "drop.txt") == b"manual-drop\n"

    pr_resp = client.post(
        f"{prefix}/pulls",
        json={"title": "Rewrite test", "source_branch": "feat", "target_branch": "main"},
        headers=WRITE,
    )
    assert pr_resp.status_code == 201, pr_resp.text
    pr_num = pr_resp.json()["number"]

    old_feat = repo.resolve_rev("feat")
    repo.checkout("main", force=True)
    repo.branch_create("alt", base)
    repo.checkout("alt", force=True)
    (repo.root / "notes.txt").write_text("line1\nrewritten\nline3\n")
    repo.add(["notes.txt"])
    rewritten_tip = repo.commit("Rewrite feat")
    assert repo.compare_and_swap_branch_with_lease("feat", old_feat, rewritten_tip, "maintainer") is True

    pr_detail = client.get(f"{prefix}/pulls/{pr_num}").json()
    assert pr_detail["rewrites"]
    assert any(r["validation_required"] for r in pr_detail["rewrites"])
    assert any(entry["actor"] == "maintainer" for entry in repo.reflog("main"))
    assert repo.audit_verify()["valid"]
