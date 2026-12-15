"""Integration tests for pull safety, clone default branch/tracking refs, identity config, and server profile."""

from __future__ import annotations

import sqlite3
from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.cli.main import app as cli_app
from talos_ci.remote import clone_remote, pull_remote, push_remote
from talos_ci.remote.http import (
    RemoteHttpError,
    format_push_error,
    remove_credential,
    save_credential,
)
from talos_ci.server import ServerSettings, create_app
from talos_ci.server.accounts import Accounts
from typer.testing import CliRunner

WRITE = {"X-Talos-Request": "1"}
runner = CliRunner()


def _create_server(tmp_path: Path) -> TestClient:
    app = create_app(ServerSettings(data_dir=tmp_path / "data", accounts_enabled=True))
    app.state.accounts.add_user("maintainer", "a safe password", admin=True)
    app.state.accounts.add_user("reader", "another password")
    return TestClient(app, base_url="https://talos.test")


def _login(client: TestClient, user: str, password: str) -> None:
    response = client.post("/api/session", json={"username": user, "password": password}, headers=WRITE)
    assert response.status_code == 200, response.text


def _setup_remote_repo(tmp_path: Path, monkeypatch) -> tuple[TestClient, str, Path]:
    client = _create_server(tmp_path)
    _login(client, "maintainer", "a safe password")
    assert client.post("/api/projects", json={"name": "wing"}, headers=WRITE).status_code == 201
    token = client.post("/api/admin/tokens", json={"label": "sync"}, headers=WRITE).json()["token"]
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {"https://talos.test": token})
    remote_url = "https://talos.test/wing"

    seed = TalosRepository.init(tmp_path / "seed")
    (seed.root / "wing.yaml").write_text("aoa: 10\nchord: 350\n")
    seed.add(["wing.yaml"])
    seed.commit("initial")
    push_remote(seed, remote_url, s3_client=client)
    return client, remote_url, seed.root


def test_pull_safety_equal_ff_ahead_diverged_and_dirty(tmp_path: Path, monkeypatch):
    client, remote_url, seed_root = _setup_remote_repo(tmp_path, monkeypatch)
    seed = TalosRepository.open(seed_root)

    # Clone into peer A and peer B
    peer_a, _ = clone_remote(remote_url, tmp_path / "peer_a", s3_client=client)
    peer_b, _ = clone_remote(remote_url, tmp_path / "peer_b", s3_client=client)

    # 1. Equal: pull is a no-op
    rep_eq = pull_remote(peer_a, "origin", s3_client=client)
    assert rep_eq["status"] == "up_to_date"

    # Peer B pushes a new commit
    (peer_b.root / "wing.yaml").write_text("aoa: 14\nchord: 350\n")
    peer_b.add(["wing.yaml"])
    b_tip = peer_b.commit("raise aoa to 14")
    push_remote(peer_b, "origin", s3_client=client)

    # 2. Dirty working tree on fast-forward: refused unless --force
    (peer_a.root / "wing.yaml").write_text("aoa: 99\nchord: 350\n")
    with pytest.raises(RuntimeError, match="uncommitted changes"):
        pull_remote(peer_a, "origin", s3_client=client)
    assert peer_a.get_ref("refs/heads/main") != b_tip

    # Force fast-forward succeeds and updates working tree
    rep_ff = pull_remote(peer_a, "origin", force=True, s3_client=client)
    assert rep_ff["status"] == "fast_forward"
    assert peer_a.get_ref("refs/heads/main") == b_tip
    assert (peer_a.root / "wing.yaml").read_text() == "aoa: 14\nchord: 350\n"

    # 3. Already ahead: local commit ahead of remote leaves local ref intact
    (peer_a.root / "wing.yaml").write_text("aoa: 16.5\nchord: 350\n")
    peer_a.add(["wing.yaml"])
    a_ahead = peer_a.commit("local ahead commit")
    rep_ahead = pull_remote(peer_a, "origin", s3_client=client)
    assert rep_ahead["status"] == "already_ahead"
    assert peer_a.get_ref("refs/heads/main") == a_ahead

    # 4. Diverged: peer B pushes a different change on a different key; peer A pulls
    (peer_b.root / "wing.yaml").write_text("aoa: 14\nchord: 385.5\n")
    peer_b.add(["wing.yaml"])
    b_div = peer_b.commit("widen chord")
    push_remote(peer_b, "origin", s3_client=client)

    with pytest.raises(RuntimeError, match="diverged"):
        pull_remote(peer_a, "origin", s3_client=client)
    # Local ref is NOT clobbered and tracking ref origin/main points to b_div
    assert peer_a.get_ref("refs/heads/main") == a_ahead
    assert peer_a.get_ref("refs/remotes/origin/main") == b_div

    # pull --merge merges diverged histories cleanly via 3-way merge
    rep_merged = pull_remote(peer_a, "origin", merge=True, s3_client=client)
    assert rep_merged["status"].startswith("merged:")
    assert "aoa: 16.5" in (peer_a.root / "wing.yaml").read_text()
    assert "chord: 385.5" in (peer_a.root / "wing.yaml").read_text()

    # Verify push recorded audit ledger event on the server repo
    server_repo = TalosRepository.open(tmp_path / "data" / "repos" / "wing")
    summary = server_repo.audit_summary()
    assert any(ev["event_kind"] == "remote_push" and ev["actor_id"] == "maintainer" for ev in summary["recent_events"])
    assert server_repo.audit_verify()["valid"]
    assert seed.root.exists()


def test_clone_uses_server_default_branch_and_records_tracking_refs(tmp_path: Path, monkeypatch):
    client = _create_server(tmp_path)
    _login(client, "maintainer", "a safe password")
    assert client.post("/api/projects", json={"name": "aero"}, headers=WRITE).status_code == 201
    token = client.post("/api/admin/tokens", json={"label": "sync"}, headers=WRITE).json()["token"]
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {"https://talos.test": token})
    remote_url = "https://talos.test/aero"

    # Seed a repo whose ONLY branches are 'develop' and 'exp-flap' (no 'main')
    seed = TalosRepository.init(tmp_path / "seed")
    (seed.root / "wing.yaml").write_text("aoa: 10\n")
    seed.add(["wing.yaml"])
    s1 = seed.commit("init")
    seed.branch_create("develop")
    seed.checkout("develop")
    seed.branch_delete("main")
    push_remote(seed, remote_url, branch="develop", s3_client=client)

    seed.branch_create("exp-flap")
    seed.checkout("exp-flap")
    (seed.root / "wing.yaml").write_text("aoa: 20\n")
    seed.add(["wing.yaml"])
    s2 = seed.commit("flap 20")
    push_remote(seed, remote_url, branch="exp-flap", s3_client=client)

    info = client.get("/v1/repos/aero")
    assert info.status_code == 200
    payload = info.json()
    assert payload["default_branch"] in {"develop", "exp-flap"}
    assert {b["name"] for b in payload["branches"]} == {"develop", "exp-flap"}

    # Clone without --branch and without explicit dest (uses repo name in cwd)
    monkeypatch.chdir(tmp_path)
    cloned, rep = clone_remote(remote_url, s3_client=client)
    assert cloned.root.resolve() == (tmp_path / "aero").resolve()
    assert rep["branch"] == payload["default_branch"]
    assert cloned.get_ref("refs/remotes/origin/develop") == s1
    assert cloned.get_ref("refs/remotes/origin/exp-flap") == s2


def test_config_whoami_logout_and_lock_owner(tmp_path: Path, monkeypatch):
    cfg_dir = tmp_path / "cfg"
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(cfg_dir))
    monkeypatch.delenv("TALOS_AUTHOR", raising=False)

    repo_dir = tmp_path / "repo"
    repo = TalosRepository.init(repo_dir)
    monkeypatch.chdir(repo_dir)

    # Set global identity via CLI
    res = runner.invoke(cli_app, ["config", "--global", "user.name", "Ada Lovelace"])
    assert res.exit_code == 0, res.output
    res = runner.invoke(cli_app, ["config", "--global", "user.email", "ada@example.com"])
    assert res.exit_code == 0, res.output

    # Reject unsupported key
    bad = runner.invoke(cli_app, ["config", "core.editor", "vim"])
    assert bad.exit_code != 0
    assert "unsupported config key" in bad.output

    # Effective author uses global [user]
    who = runner.invoke(cli_app, ["whoami", "--json"])
    assert who.exit_code == 0, who.output
    assert "Ada Lovelace <ada@example.com>" in who.output

    # Repo-scoped override beats global
    res = runner.invoke(cli_app, ["config", "user.email", "ada@motorsport.org"])
    assert res.exit_code == 0, res.output
    got = runner.invoke(cli_app, ["config", "user.email"])
    assert got.exit_code == 0
    assert got.output.strip() == "ada@motorsport.org"

    # Commit records formatted author
    (repo_dir / "params.yaml").write_text("x: 1\n")
    repo.add(["params.yaml"])
    snap_id = repo.commit("test identity")
    assert repo.get_snapshot(snap_id)["snapshot"]["author"] == "Ada Lovelace <ada@motorsport.org>"

    # Lock acquired by user uses email and remains unlockable after changing display name
    lock_rec = repo.lock("params.yaml", reason="editing")
    assert lock_rec["owner"] == "ada@motorsport.org"
    runner.invoke(cli_app, ["config", "user.name", "A. Lovelace"])
    repo.unlock("params.yaml")

    # Unset repo email falls back to global
    runner.invoke(cli_app, ["config", "--unset", "user.email"])
    assert runner.invoke(cli_app, ["config", "user.email"]).output.strip() == "ada@example.com"

    # Login credential save & logout
    save_credential("https://talos.example.com", "talos_tok123")
    who2 = runner.invoke(cli_app, ["whoami"])
    assert "https://talos.example.com" in who2.output
    out = runner.invoke(cli_app, ["logout", "https://talos.example.com"])
    assert out.exit_code == 0
    assert "Logged out" in out.output
    assert not remove_credential("https://talos.example.com")


def test_push_error_mapping():
    assert "talos pull" in format_push_error(RemoteHttpError(409, "Remote branch has history absent from the push."))
    assert "protected" in format_push_error(RemoteHttpError(403, "Branch main is protected."), branch="main")
    assert "read-only" in format_push_error(RemoteHttpError(403, "Project write access is required."))
    assert "talos login https://t.io" in format_push_error(RemoteHttpError(401, "Log in.", origin="https://t.io"))
    assert "wing.stl" in format_push_error(RemoteHttpError(423, "Path wing.stl locked by bob"))


def test_server_profile_migration_and_web_commit_author(tmp_path: Path):
    # Create an old-schema server.sqlite without display_name / email columns
    data_dir = tmp_path / "data"
    data_dir.mkdir()
    db_path = data_dir / "server.sqlite"
    conn = sqlite3.connect(db_path)
    conn.execute("CREATE TABLE users (username TEXT PRIMARY KEY, password TEXT NOT NULL, admin INTEGER NOT NULL)")
    conn.commit()
    conn.close()

    # Opening Accounts migrates the schema cleanly
    accounts = Accounts(data_dir)
    accounts.add_user("maintainer", "a safe password", admin=True)

    app = create_app(ServerSettings(data_dir=data_dir, accounts_enabled=True))
    client = TestClient(app, base_url="https://talos.test")
    _login(client, "maintainer", "a safe password")

    # Update profile
    patch = client.patch(
        "/api/account/profile",
        json={"display_name": "Ada Lovelace", "email": "ada@example.com"},
        headers=WRITE,
    )
    assert patch.status_code == 200, patch.text
    assert patch.json()["user"]["display_name"] == "Ada Lovelace"
    assert patch.json()["user"]["email"] == "ada@example.com"

    # /api/session reflects updated profile
    sess = client.get("/api/session").json()
    assert sess["user"]["display_name"] == "Ada Lovelace"
    assert sess["user"]["email"] == "ada@example.com"

    # Web commit uses "Display Name <email>" while lock checks stay on username
    assert client.post("/api/projects", json={"name": "wing"}, headers=WRITE).status_code == 201
    lock_res = client.post(
        "/api/repos/wing/locks",
        json={"path": "README.md", "reason": "editing"},
        headers=WRITE,
    )
    assert lock_res.status_code == 200
    assert lock_res.json()["owner"] == "maintainer"

    commit_res = client.post(
        "/api/repos/wing/commits",
        json={
            "branch": "main",
            "parent": None,
            "message": "Initial web commit",
            "changes": [{"path": "README.md", "text": "# Hello\n"}],
        },
        headers=WRITE,
    )
    assert commit_res.status_code == 201, commit_res.text
    repo = TalosRepository.open(data_dir / "repos" / "wing")
    snap = repo.get_snapshot(commit_res.json()["snapshot_id"])
    assert snap["snapshot"]["author"] == "Ada Lovelace <ada@example.com>"
