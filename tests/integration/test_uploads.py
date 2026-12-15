"""Integration tests for M2: projects, non-admin creation, reserved names, and multipart/folder/zip uploads."""

from __future__ import annotations

import io
import zipfile
from pathlib import Path

import numpy as np
from fastapi.testclient import TestClient
from talos_ci.server import ServerSettings, create_app


def _write_ascii_cube(dest: Path, scale: float = 1.0) -> None:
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
    lines = ["solid cube"]
    for a, b, c in faces:
        lines.append("  facet normal 0 0 1")
        lines.append("    outer loop")
        for pt in (v[a], v[b], v[c]):
            lines.append(f"      vertex {pt[0]:.6f} {pt[1]:.6f} {pt[2]:.6f}")
        lines.append("    endloop")
        lines.append("  endfacet")
    lines.append("endsolid cube\n")
    dest.write_text("\n".join(lines), encoding="utf-8")

WRITE = {"X-Talos-Request": "1"}


def _server(tmp_path: Path, **kwargs) -> TestClient:
    settings = ServerSettings(
        data_dir=tmp_path / "data",
        accounts_enabled=True,
        **kwargs,
    )
    app = create_app(settings)
    app.state.accounts.add_user("alice", "alice-safe-pass", admin=False)
    app.state.accounts.add_user("bob", "bob-safe-password", admin=False)
    app.state.accounts.add_user("admin", "admin-safe-password", admin=True)
    return TestClient(app, base_url="https://talos.test")


def _login(client: TestClient, username: str, password: str) -> None:
    resp = client.post("/api/session", json={"username": username, "password": password}, headers=WRITE)
    assert resp.status_code == 200, resp.text


def test_non_admin_can_create_project_and_reserved_names_rejected(tmp_path: Path) -> None:
    client = _server(tmp_path)
    _login(client, "alice", "alice-safe-pass")

    for bad in ("api", "API", "new", "settings", "assets", "robots.txt", "health"):
        resp = client.post("/api/projects", json={"name": bad}, headers=WRITE)
        assert resp.status_code == 400, (bad, resp.text)

    created = client.post(
        "/api/projects",
        json={"name": "fs26-wing", "description": "Rear wing package", "regulation_profile": "fsae-2026"},
        headers=WRITE,
    )
    assert created.status_code == 201, created.text
    assert created.json()["role"] == "admin"

    # Alice sees it with summary metadata and can manage members.
    summary = client.get("/api/projects", params={"summary": "1"})
    assert summary.status_code == 200
    proj = summary.json()["projects"][0]
    assert proj["id"] == "fs26-wing"
    assert proj["description"] == "Rear wing package"
    assert proj["regulation_profile"] == "fsae-2026"

    grant = client.put(
        "/api/admin/repos/fs26-wing/members",
        json={"username": "bob", "role": "write"},
        headers=WRITE,
    )
    assert grant.status_code == 200


def test_folder_upload_conflicts_stale_parent_and_missing_header(tmp_path: Path) -> None:
    client = _server(tmp_path)
    _login(client, "alice", "alice-safe-pass")
    assert client.post("/api/projects", json={"name": "aero"}, headers=WRITE).status_code == 201

    # Missing X-Talos-Request header -> 403
    no_hdr = client.post(
        "/api/repos/aero/uploads",
        data={"branch": "main", "message": "Try upload"},
        files=[("files[]", ("README.md", b"# Aero\n", "text/markdown"))],
    )
    assert no_hdr.status_code == 403

    # Folder upload into empty project
    up1 = client.post(
        "/api/repos/aero/uploads",
        data={
            "branch": "main",
            "parent": "",
            "message": "Upload case folder",
            "paths[]": ["case/system/controlDict", "case/0/U"],
        },
        files=[
            ("files[]", ("controlDict", b"application simpleFoam;\n", "text/plain")),
            ("files[]", ("U", b"internalField uniform (20 0 0);\n", "text/plain")),
        ],
        headers=WRITE,
    )
    assert up1.status_code == 201, up1.text
    snap1 = up1.json()["snapshot_id"]
    assert len(up1.json()["files"]) == 2

    # Existing path without replace -> 409 with conflicts list
    conflict = client.post(
        "/api/repos/aero/uploads",
        data={
            "branch": "main",
            "parent": snap1,
            "message": "Duplicate",
            "paths[]": ["case/0/U"],
        },
        files=[("files[]", ("U", b"internalField uniform (25 0 0);\n", "text/plain"))],
        headers=WRITE,
    )
    assert conflict.status_code == 409
    assert conflict.json()["conflicts"] == ["case/0/U"]

    # With replace=true -> 201
    replaced = client.post(
        "/api/repos/aero/uploads",
        data={
            "branch": "main",
            "parent": snap1,
            "message": "Replace U",
            "replace": "true",
            "paths[]": ["case/0/U"],
        },
        files=[("files[]", ("U", b"internalField uniform (25 0 0);\n", "text/plain"))],
        headers=WRITE,
    )
    assert replaced.status_code == 201, replaced.text
    snap2 = replaced.json()["snapshot_id"]
    assert snap2 != snap1

    # Stale parent -> 409
    stale = client.post(
        "/api/repos/aero/uploads",
        data={
            "branch": "main",
            "parent": snap1,
            "message": "Stale",
            "paths[]": ["notes.txt"],
        },
        files=[("files[]", ("notes.txt", b"hello\n", "text/plain"))],
        headers=WRITE,
    )
    assert stale.status_code == 409


def test_upload_oversize_returns_413(tmp_path: Path) -> None:
    client = _server(tmp_path, max_upload_bytes=1024)
    _login(client, "alice", "alice-safe-pass")
    assert client.post("/api/projects", json={"name": "tiny"}, headers=WRITE).status_code == 201

    resp = client.post(
        "/api/repos/tiny/uploads",
        data={"branch": "main", "message": "Too big"},
        files=[("files[]", ("big.bin", b"x" * 4096, "application/octet-stream"))],
        headers=WRITE,
    )
    assert resp.status_code == 413


def test_zip_safety_checks_and_valid_extraction(tmp_path: Path) -> None:
    client = _server(tmp_path, max_expanded_bytes=2 * 1024 * 1024)
    _login(client, "alice", "alice-safe-pass")
    assert client.post("/api/projects", json={"name": "zips"}, headers=WRITE).status_code == 201

    def _upload_zip(buf: bytes) -> int:
        return client.post(
            "/api/repos/zips/uploads",
            data={"branch": "main", "message": "Zip upload", "extract_zip": "true"},
            files=[("files[]", ("archive.zip", buf, "application/zip"))],
            headers=WRITE,
        ).status_code

    # 1. Zip slip
    b1 = io.BytesIO()
    with zipfile.ZipFile(b1, "w") as zf:
        zf.writestr("../escape.txt", "bad")
    assert _upload_zip(b1.getvalue()) == 400

    # 2. Symlink entry
    b2 = io.BytesIO()
    with zipfile.ZipFile(b2, "w") as zf:
        zi = zipfile.ZipInfo("link")
        zi.create_system = 3
        zi.external_attr = (0o120777 << 16)
        zf.writestr(zi, "/etc/passwd")
    assert _upload_zip(b2.getvalue()) == 400

    # 3. Encrypted entry flag
    b3 = io.BytesIO()
    with zipfile.ZipFile(b3, "w") as zf:
        zf.writestr("secret.txt", "hello")
    raw = bytearray(b3.getvalue())
    # Set bit 0 (encrypted) in local file header and central directory flags
    raw[6] |= 0x01
    cd_idx = raw.find(b"PK\x01\x02")
    raw[cd_idx + 8] |= 0x01
    assert _upload_zip(bytes(raw)) == 400

    # 4. Zip bomb (highly compressible 3 MB zeroes > 2 MB max_expanded_bytes)
    b4 = io.BytesIO()
    with zipfile.ZipFile(b4, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("bomb.bin", b"\x00" * (3 * 1024 * 1024))
    assert _upload_zip(b4.getvalue()) == 413

    # 5. Valid zip skipping __MACOSX and .DS_Store
    b5 = io.BytesIO()
    with zipfile.ZipFile(b5, "w") as zf:
        zf.writestr("__MACOSX/._foo", "junk")
        zf.writestr(".DS_Store", "junk")
        zf.writestr("mycase/system/controlDict", "application simpleFoam;\n")
    ok = client.post(
        "/api/repos/zips/uploads",
        data={"branch": "main", "message": "Valid zip", "extract_zip": "true"},
        files=[("files[]", ("case.zip", b5.getvalue(), "application/zip"))],
        headers=WRITE,
    )
    assert ok.status_code == 201, ok.text
    assert [f["path"] for f in ok.json()["files"]] == ["mycase/system/controlDict"]


def test_lock_owner_gets_201_and_other_user_gets_423_plus_stl_normalization(tmp_path: Path) -> None:
    client = _server(tmp_path)
    _login(client, "alice", "alice-safe-pass")
    assert client.post("/api/projects", json={"name": "locked"}, headers=WRITE).status_code == 201
    assert client.put(
        "/api/admin/repos/locked/members",
        json={"username": "bob", "role": "write"},
        headers=WRITE,
    ).status_code == 200

    ascii_stl = tmp_path / "part.stl"
    _write_ascii_cube(ascii_stl, scale=0.2)  # 0.2 m cube -> 200 mm after m->mm scaling

    # Upload ASCII STL with convert + meters -> mm
    up = client.post(
        "/api/repos/locked/uploads",
        data={
            "branch": "main",
            "message": "Upload wing",
            "stl_ascii": "convert",
            "stl_units": "m",
            "target_dir": "cad",
        },
        files=[("files[]", ("part.stl", ascii_stl.read_bytes(), "model/stl"))],
        headers=WRITE,
    )
    assert up.status_code == 201, up.text
    file_rec = up.json()["files"][0]
    assert file_rec["path"] == "cad/part.stl"
    assert file_rec["normalized"]["from"] == "ascii"
    assert file_rec["normalized"]["to"] == "binary"
    assert file_rec["normalized"]["scale"] == 1000.0
    snap1 = up.json()["snapshot_id"]

    # Check commit trailer
    snaps = client.get("/api/repos/locked/snapshots").json()["snapshots"]
    assert "Talos-Normalized: cad/part.stl" in snaps[0]["message"]

    # Alice locks cad/part.stl
    assert client.post("/api/repos/locked/locks", json={"path": "cad/part.stl"}, headers=WRITE).status_code == 200

    # Alice (lock owner) replaces cad/part.stl -> 201
    _write_ascii_cube(ascii_stl, scale=0.25)
    owner_up = client.post(
        "/api/repos/locked/uploads",
        data={
            "branch": "main",
            "parent": snap1,
            "message": "Owner update",
            "replace": "true",
            "stl_ascii": "convert",
            "stl_units": "m",
            "target_dir": "cad",
        },
        files=[("files[]", ("part.stl", ascii_stl.read_bytes(), "model/stl"))],
        headers=WRITE,
    )
    assert owner_up.status_code == 201, owner_up.text
    snap2 = owner_up.json()["snapshot_id"]

    # Create a non-protected branch so Bob has branch-write access and hits the lock check (423)
    assert client.post(
        "/api/repos/locked/branches",
        json={"name": "feat/wing", "start": snap2},
        headers=WRITE,
    ).status_code == 201

    # Switch to Bob -> Bob tries to replace locked file -> 423
    client.delete("/api/session", headers=WRITE)
    _login(client, "bob", "bob-safe-password")
    _write_ascii_cube(ascii_stl, scale=0.3)
    bob_up = client.post(
        "/api/repos/locked/uploads",
        data={
            "branch": "feat/wing",
            "parent": snap2,
            "message": "Bob update",
            "replace": "true",
            "target_dir": "cad",
        },
        files=[("files[]", ("part.stl", ascii_stl.read_bytes(), "model/stl"))],
        headers=WRITE,
    )
    assert bob_up.status_code == 423, bob_up.text
