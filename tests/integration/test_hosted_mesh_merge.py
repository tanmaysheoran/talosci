"""Hosted HTTP integration tests for OpenFOAM mesh merge review, PR persistence, and security."""

from __future__ import annotations

import io
import zipfile
from pathlib import Path

from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.server import ServerSettings, create_app
from talos_ci.server.mesh_merges import merge_root, write_merge_state
from talos_ci.server.workspaces import initialize_workspace, publish_snapshot
from test_polymesh_merge_cli import MESH_DIR, _build_strip, _write_points, _write_tet_mesh

WRITE = {"X-Talos-Request": "1"}


def _make_app(data_dir: Path, *, seed_users: bool = False):
    app = create_app(ServerSettings(data_dir=data_dir, accounts_enabled=True))
    if seed_users:
        app.state.accounts.add_user("maintainer", "a safe password", admin=True)
        app.state.accounts.add_user("writer2", "writer password")
        app.state.accounts.add_user("reader", "reader password")
    return app


def _grant_role(app, username: str, repo: str, role: str) -> None:
    with app.state.accounts.connect() as db:
        db.execute(
            "INSERT OR REPLACE INTO repo_members (repo, username, role) VALUES (?, ?, ?)",
            (repo, username, role),
        )


def _login(client: TestClient, username: str, password: str) -> None:
    resp = client.post(
        "/api/session", json={"username": username, "password": password}, headers=WRITE
    )
    assert resp.status_code == 200, resp.text


def _seed_conflict_repo(repo_dir: Path):
    repo = TalosRepository.init(repo_dir, offline=True)
    repo.config_set("merge.mesh.authoritative_paths", MESH_DIR)
    repo.config_set("merge.mesh.auto_merge", "independent")
    pts, tets = _build_strip(10, 1, 1)
    _write_tet_mesh(repo_dir / MESH_DIR, pts, tets)
    (repo_dir / "run.sh").write_text("#!/bin/sh\necho ok\n", encoding="utf-8")
    (repo_dir / "run.sh").chmod(0o755)
    repo.add(["."])
    repo.commit("Baseline mesh", author="Eng")

    repo.branch_create("feat")
    repo.checkout("feat")
    theirs = list(pts)
    theirs[5] = (theirs[5][0], theirs[5][1] + 1.0 / 64.0, theirs[5][2])
    theirs[10] = (theirs[10][0] + 1.0 / 64.0, theirs[10][1], theirs[10][2])
    _write_points(repo_dir / MESH_DIR, theirs)
    repo.add(["."])
    repo.commit("Feat edits", author="Eng")

    repo.checkout("main")
    ours = list(pts)
    ours[5] = (ours[5][0], ours[5][1] - 1.0 / 64.0, ours[5][2])
    ours[0] = (ours[0][0] - 1.0 / 64.0, ours[0][1], ours[0][2])
    _write_points(repo_dir / MESH_DIR, ours)
    repo.add(["."])
    repo.commit("Main edits", author="Eng")
    return repo, pts, tets


def _mesh_zip(mesh_dir: Path, *, bad_path: str | None = None, symlink: bool = False) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        if bad_path is not None:
            zf.writestr(bad_path, b"evil")
            return buf.getvalue()
        if symlink:
            info = zipfile.ZipInfo("points")
            info.external_attr = 0o120777 << 16
            zf.writestr(info, b"/etc/passwd")
            return buf.getvalue()
        for f in sorted(mesh_dir.iterdir()):
            if f.is_file():
                zf.write(f, arcname=f"polyMesh/{f.name}")
    return buf.getvalue()


def test_pr_mesh_merge_survives_restart_enforces_rbac_and_publishes_once(tmp_path: Path):
    data_dir = tmp_path / "data"
    repo_dir = data_dir / "repos" / "aero"
    repo, _pts, _tets = _seed_conflict_repo(repo_dir)
    prefix = "/api/repos/aero"

    app1 = _make_app(data_dir, seed_users=True)
    _grant_role(app1, "writer2", "aero", "write")
    _grant_role(app1, "reader", "aero", "read")
    with TestClient(app1, base_url="https://talos.test") as client:
        _login(client, "maintainer", "a safe password")
        pr_resp = client.post(
            f"{prefix}/pulls",
            json={"title": "Merge aero mesh", "source_branch": "feat", "target_branch": "main"},
            headers=WRITE,
        )
        assert pr_resp.status_code == 201, pr_resp.text
        pr_num = pr_resp.json()["number"]

        paused = client.post(
            f"{prefix}/pulls/{pr_num}/merge", json={"admin_override": False}, headers=WRITE
        )
        assert paused.status_code == 200, paused.text
        pdata = paused.json()
        assert pdata["pending"] is True
        assert pdata["pull"]["state"] == "open"
        assert pdata["pull"]["pending_merge"]["pr_number"] if "pr_number" in (pdata["pull"]["pending_merge"] or {}) else pdata["pull"]["pending_merge"]["branch"] == "main"
        assert pdata["mesh_merge"]["phase"] == "needs_resolution"

    app2 = _make_app(data_dir)
    with TestClient(app2, base_url="https://talos.test") as client2:
        _login(client2, "reader", "reader password")
        assert client2.get(f"{prefix}/merges").json() == {"branches": ["main"]}
        view = client2.get(f"{prefix}/merge", params={"branch": "main"})
        assert view.status_code == 200
        vdata = view.json()
        assert vdata["pending"] is True
        assert vdata["permissions"]["can_approve"] is False
        assert vdata["pr_number"] == pr_num

        regions_resp = client2.get(
            f"{prefix}/merge/regions", params={"branch": "main", "group": MESH_DIR}
        )
        assert regions_resp.status_code == 200
        regions = regions_resp.json()["regions"]
        conflict_reg = next(r for r in regions if r["severity"] == "conflict")

        prev_resp = client2.get(
            f"{prefix}/merge/preview",
            params={"branch": "main", "group": MESH_DIR, "side": "ours", "max_triangles": 5000},
        )
        assert prev_resp.status_code == 200
        assert prev_resp.json()["exact_triangle_count"] > 0

        forbid = client2.post(
            f"{prefix}/resolve",
            json={"branch": "main", "path": MESH_DIR, "region": conflict_reg["region_id"], "side": "theirs"},
            headers=WRITE,
        )
        assert forbid.status_code == 403

        _login(client2, "writer2", "writer password")
        not_owner = client2.delete(f"{prefix}/merge", params={"branch": "main"}, headers=WRITE)
        assert not_owner.status_code == 403

        _login(client2, "maintainer", "a safe password")
        gen1 = vdata["generation"]
        r1 = client2.post(
            f"{prefix}/resolve",
            json={
                "branch": "main",
                "path": MESH_DIR,
                "region": conflict_reg["region_id"],
                "side": "theirs",
                "expected_generation": gen1,
                "request_id": "req-reg-1",
            },
            headers=WRITE,
        )
        assert r1.status_code == 200, r1.text
        r1_data = r1.json()
        cid = r1_data["mesh_merge"]["groups"][0]["candidate_id"]
        assert cid is not None

        r1_dup = client2.post(
            f"{prefix}/resolve",
            json={
                "branch": "main",
                "path": MESH_DIR,
                "region": conflict_reg["region_id"],
                "side": "theirs",
                "expected_generation": r1_data["generation"],
                "request_id": "req-reg-1",
            },
            headers=WRITE,
        )
        assert r1_dup.status_code == 200

        blocked_put = client2.put(f"{prefix}/merge", params={"branch": "main"}, headers=WRITE)
        assert blocked_put.status_code == 409

        acc = client2.post(
            f"{prefix}/merge/accept",
            json={
                "branch": "main",
                "candidate_id": cid,
                "expected_generation": r1_data["generation"],
                "request_id": "req-acc-1",
            },
            headers=WRITE,
        )
        assert acc.status_code == 200, acc.text
        assert acc.json()["mesh_merge"]["phase"] == "ready"

        done = client2.put(f"{prefix}/merge", params={"branch": "main"}, headers=WRITE)
        assert done.status_code == 200, done.text
        ddata = done.json()
        assert ddata["status"] == "merged"
        assert ddata["pending"] is False
        assert ddata["pull"]["state"] == "merged"
        assert ddata["published_snapshot"] == repo.resolve_rev("main")
        assert client2.get(f"{prefix}/merge", params={"branch": "main"}).json()["status"] == "none"
        assert client2.get(f"{prefix}/merges").json() == {"branches": []}


def test_hosted_stale_source_upload_security_receipt_and_mode_lock(tmp_path: Path):
    data_dir = tmp_path / "data"
    repo_dir = data_dir / "repos" / "aero"
    repo, pts, tets = _seed_conflict_repo(repo_dir)
    prefix = "/api/repos/aero"

    app = _make_app(data_dir, seed_users=True)
    _grant_role(app, "writer2", "aero", "write")
    with TestClient(app, base_url="https://talos.test") as client:
        _login(client, "maintainer", "a safe password")
        pending = client.post(
            f"{prefix}/merge", json={"branch": "main", "source": "feat"}, headers=WRITE
        )
        assert pending.status_code == 200
        assert pending.json()["pending"] is True

        regen = client.post(
            f"{prefix}/merge/regenerate",
            json={"branch": "main", "group": MESH_DIR},
            headers=WRITE,
        )
        assert regen.status_code == 200
        assert regen.json()["status"] == "plugin_unavailable"

        bad_trav = client.post(
            f"{prefix}/merge/upload",
            data={"branch": "main", "group": MESH_DIR},
            files={"archive": ("evil.zip", _mesh_zip(repo_dir / MESH_DIR, bad_path="../escape"), "application/zip")},
            headers=WRITE,
        )
        assert bad_trav.status_code == 422

        bad_sym = client.post(
            f"{prefix}/merge/upload",
            data={"branch": "main", "group": MESH_DIR},
            files={"archive": ("sym.zip", _mesh_zip(repo_dir / MESH_DIR, symlink=True), "application/zip")},
            headers=WRITE,
        )
        assert bad_sym.status_code == 422

        alt = tmp_path / "good_mesh"
        _write_tet_mesh(alt, pts, tets)
        good_up = client.post(
            f"{prefix}/merge/upload",
            data={"branch": "main", "group": MESH_DIR},
            files={"archive": ("mesh.zip", _mesh_zip(alt), "application/zip")},
            headers=WRITE,
        )
        assert good_up.status_code == 200, good_up.text
        cid = good_up.json()["mesh_merge"]["groups"][0]["candidate_id"]
        assert cid is not None

        feat_tip = repo.resolve_rev("feat")
        client.post(
            f"{prefix}/commits",
            json={
                "branch": "feat",
                "parent": feat_tip,
                "message": "Advance source branch",
                "changes": [{"path": "extra.txt", "text": "moved\n"}],
            },
            headers=WRITE,
        )
        stale_acc = client.post(
            f"{prefix}/merge/accept",
            json={"branch": "main", "candidate_id": cid},
            headers=WRITE,
        )
        assert stale_acc.status_code == 409

        cancelled = client.delete(f"{prefix}/merge", params={"branch": "main"}, headers=WRITE)
        assert cancelled.status_code == 200

        pr_resp = client.post(
            f"{prefix}/pulls",
            json={"title": "Receipt recovery", "source_branch": "feat", "target_branch": "main"},
            headers=WRITE,
        )
        pr_num = pr_resp.json()["number"]
        loc = merge_root(repo, "main")
        (loc / "worktree").mkdir(parents=True)
        write_merge_state(
            loc,
            {
                "branch": "main",
                "parent": repo.resolve_rev("main"),
                "source": repo.resolve_rev("feat"),
                "source_branch": "feat",
                "actor": "maintainer",
                "pr_number": pr_num,
                "published_snapshot": repo.resolve_rev("main"),
            },
        )
        rec = client.put(f"{prefix}/merge", params={"branch": "main"}, headers=WRITE)
        assert rec.status_code == 200
        assert rec.json()["pull"]["state"] == "merged"

    repo.lock("run.sh", owner="maintainer", reason="hold script")
    scratch_root = tmp_path / "mode_scratch"
    scratch_root.mkdir()
    parent = repo.resolve_rev("main")
    scratch = initialize_workspace(repo, scratch_root, parent, branch="main")
    assert ((scratch_root / "run.sh").stat().st_mode & 0o111) != 0
    (scratch_root / "run.sh").chmod(0o644)
    scratch.add(["run.sh"])
    mode_snap = scratch.commit("Drop executable bit", author="writer2")
    import pytest
    from fastapi import HTTPException

    with pytest.raises(HTTPException) as exc_info:
        publish_snapshot(repo, scratch, "main", parent, mode_snap, "writer2")
    assert exc_info.value.status_code == 423
