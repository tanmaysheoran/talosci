"""End-to-end tests for OpenFOAM polyMesh merge PyO3 bindings and CLI workflows."""

from __future__ import annotations

import json
import struct
from pathlib import Path

from talos_ci import TalosRepository
from talos_ci.cli.main import app
from talos_ci.remote import clone_remote, pull_remote, push_remote
from typer.testing import CliRunner

runner = CliRunner()
MESH_DIR = "case/constant/polyMesh"


def _foam_list(count: int, payload: bytes) -> bytes:
    return f"{count}\n(".encode() + payload + b")\n"


def _write_points(directory: Path, points: list[tuple[float, float, float]]) -> None:
    header = (
        b"FoamFile\n{\n    version     2.0;\n    format      binary;\n"
        b'    class       vectorField;\n    arch        "LSB;label=32;scalar=64";\n'
        b'    location    "constant/polyMesh";\n    object      points;\n}\n'
    )
    payload = b"".join(struct.pack("<3d", *p) for p in points)
    (directory / "points").write_bytes(header + _foam_list(len(points), payload))


def _build_strip(nx: int, ny: int = 1, nz: int = 1):
    def idx(x: int, y: int, z: int) -> int:
        return x + y * (nx + 1) + z * (nx + 1) * (ny + 1)

    pts = [
        (float(x), float(y), float(z))
        for z in range(nz + 1)
        for y in range(ny + 1)
        for x in range(nx + 1)
    ]
    perms = ((0, 1, 2), (0, 2, 1), (1, 0, 2), (1, 2, 0), (2, 0, 1), (2, 1, 0))
    tets = []
    for z in range(nz):
        for y in range(ny):
            for x in range(nx):
                for perm in perms:
                    c = [x, y, z]
                    v0 = idx(*c)
                    c[perm[0]] += 1
                    v1 = idx(*c)
                    c[perm[1]] += 1
                    v2 = idx(*c)
                    c[perm[2]] += 1
                    v3 = idx(*c)
                    tets.append((v0, v1, v2, v3))
    return pts, tets


def _write_tet_mesh(directory: Path, points: list[tuple[float, float, float]], tets: list[tuple[int, int, int, int]]) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    face_map: dict[tuple[int, int, int], list[tuple[int, tuple[int, int, int]]]] = {}
    for cid, tet in enumerate(tets):
        p0, p1, p2, p3 = (points[i] for i in tet)
        a = (p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2])
        b = (p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2])
        c = (p3[0] - p0[0], p3[1] - p0[1], p3[2] - p0[2])
        cx = b[1] * c[2] - b[2] * c[1]
        cy = b[2] * c[0] - b[0] * c[2]
        cz = b[0] * c[1] - b[1] * c[0]
        det = a[0] * cx + a[1] * cy + a[2] * cz
        t = tet if det >= 0.0 else (tet[0], tet[2], tet[1], tet[3])
        for f in (
            (t[1], t[2], t[3]),
            (t[0], t[3], t[2]),
            (t[0], t[1], t[3]),
            (t[0], t[2], t[1]),
        ):
            face_map.setdefault(tuple(sorted(f)), []).append((cid, f))
    internal = []
    boundary = []
    for uses in face_map.values():
        if len(uses) == 2:
            (c0, f0), (c1, f1) = uses
            internal.append((c0, c1, f0) if c0 < c1 else (c1, c0, f1))
        else:
            boundary.append(uses[0])
    internal.sort(key=lambda item: (item[0], item[1]))
    n_internal = len(internal)
    offsets = [0]
    labels: list[int] = []
    owners: list[int] = []
    neighbours: list[int] = []
    for own, nei, face in internal:
        labels.extend(face)
        offsets.append(len(labels))
        owners.append(own)
        neighbours.append(nei)
    for own, face in boundary:
        labels.extend(face)
        offsets.append(len(labels))
        owners.append(own)

    _write_points(directory, points)
    faces_hdr = (
        b"FoamFile\n{\n    version     2.0;\n    format      binary;\n"
        b'    class       faceCompactList;\n    arch        "LSB;label=32;scalar=64";\n'
        b'    location    "constant/polyMesh";\n    object      faces;\n}\n'
    )
    (directory / "faces").write_bytes(
        faces_hdr
        + _foam_list(len(offsets), struct.pack(f"<{len(offsets)}I", *offsets))
        + _foam_list(len(labels), struct.pack(f"<{len(labels)}I", *labels))
    )
    note = f"nPoints:{len(points)} nCells:{len(tets)} nFaces:{len(owners)} nInternalFaces:{n_internal}"
    for name, vals in (("owner", owners), ("neighbour", neighbours)):
        hdr = (
            "FoamFile\n{\n    version     2.0;\n    format      binary;\n"
            '    class       labelList;\n    arch        "LSB;label=32;scalar=64";\n'
            f'    note        "{note}";\n'
            f'    location    "constant/polyMesh";\n    object      {name};\n}}\n'
        ).encode()
        (directory / name).write_bytes(
            hdr + _foam_list(len(vals), struct.pack(f"<{len(vals)}I", *vals))
        )
    bnd = (
        "FoamFile\n{\n    version     2.0;\n    format      ascii;\n"
        '    class       polyBoundaryMesh;\n    location    "constant/polyMesh";\n'
        "    object      boundary;\n}\n1\n(\n    wall\n    {\n"
        f"        type            wall;\n        nFaces          {len(boundary)};\n"
        f"        startFace       {n_internal};\n    }}\n)\n"
    )
    (directory / "boundary").write_text(bnd, encoding="utf-8")


def _setup_repo(tmp_path: Path, *, auto_merge: str = "independent") -> tuple[TalosRepository, list, list]:
    repo = TalosRepository.init(tmp_path, offline=True)
    repo.config_set("merge.mesh.authoritative_paths", MESH_DIR)
    repo.config_set("merge.mesh.auto_merge", auto_merge)
    pts, tets = _build_strip(10, 1, 1)
    _write_tet_mesh(tmp_path / MESH_DIR, pts, tets)
    repo.add(["."])
    repo.commit("Baseline mesh", author="Eng")
    return repo, pts, tets


def test_cli_disjoint_auto_merge_and_review_workflow(tmp_path, monkeypatch):
    repo, pts, _tets = _setup_repo(tmp_path, auto_merge="independent")
    monkeypatch.chdir(tmp_path)

    repo.branch_create("feat")
    repo.checkout("feat")
    right = list(pts)
    right[10] = (right[10][0] + 1.0 / 64.0, right[10][1], right[10][2])
    _write_points(tmp_path / MESH_DIR, right)
    repo.add(["."])
    repo.commit("Move right end", author="Eng")

    repo.checkout("main")
    left = list(pts)
    left[0] = (left[0][0] - 1.0 / 64.0, left[0][1], left[0][2])
    _write_points(tmp_path / MESH_DIR, left)
    repo.add(["."])
    repo.commit("Move left end", author="Eng")

    res = runner.invoke(app, ["merge", "feat", "--json"])
    assert res.exit_code == 0, res.output
    data = json.loads(res.output)
    assert data["schema_version"] == 2
    assert data["status"] == "merged"
    assert data["pending"] is False
    assert data["published_snapshot"] == data["snapshot_id"]


def test_cli_review_preview_guards_accept_and_region_resolution(tmp_path, monkeypatch):
    repo, pts, _tets = _setup_repo(tmp_path, auto_merge="independent")
    monkeypatch.chdir(tmp_path)

    repo.branch_create("conflict-branch")
    repo.checkout("conflict-branch")
    theirs = list(pts)
    theirs[5] = (theirs[5][0], theirs[5][1] + 1.0 / 64.0, theirs[5][2])
    theirs[10] = (theirs[10][0] + 1.0 / 64.0, theirs[10][1], theirs[10][2])
    _write_points(tmp_path / MESH_DIR, theirs)
    repo.add(["."])
    repo.commit("Theirs conflict and right edit", author="Eng")

    repo.checkout("main")
    ours = list(pts)
    ours[5] = (ours[5][0], ours[5][1] - 1.0 / 64.0, ours[5][2])
    ours[0] = (ours[0][0] - 1.0 / 64.0, ours[0][1], ours[0][2])
    _write_points(tmp_path / MESH_DIR, ours)
    repo.add(["."])
    repo.commit("Ours conflict and left edit", author="Eng")

    res = runner.invoke(app, ["merge", "conflict-branch"])
    assert res.exit_code == 1
    assert "Mesh merge conflict" in res.output
    assert "talos merge --preview" in res.output

    bad_combo = runner.invoke(app, ["merge", "--preview", "--abort"])
    assert bad_combo.exit_code == 2

    bad_resolve = runner.invoke(
        app, ["resolve", MESH_DIR, "--region", "abc", "--whole-mesh", "--ours"]
    )
    assert bad_resolve.exit_code == 2

    bad_base = runner.invoke(app, ["resolve", MESH_DIR, "--base"])
    assert bad_base.exit_code == 2

    bare_file = runner.invoke(app, ["resolve", f"{MESH_DIR}/points", "--ours"])
    assert bare_file.exit_code != 0

    prev = runner.invoke(app, ["merge", "--preview", "--json"])
    assert prev.exit_code == 0, prev.output
    prev_data = json.loads(prev.output)
    assert prev_data["pending"] is True
    assert prev_data["mesh_merge"]["phase"] == "needs_resolution"
    assert prev_data["regions"][MESH_DIR]["regions"]

    st = runner.invoke(app, ["status", "--json"])
    assert st.exit_code == 0
    assert json.loads(st.output)["mesh_merge"]["phase"] == "needs_resolution"

    preview_3d = repo.mesh_merge_preview(MESH_DIR, side="ours", max_triangles=2000)
    assert preview_3d["exact_triangle_count"] > 0
    assert len(preview_3d["indices"]) == preview_3d["displayed_triangle_count"] * 3

    regions = repo.mesh_merge_regions(MESH_DIR)["regions"]
    conflict_reg = next(r for r in regions if r["severity"] == "conflict")

    reg_res = runner.invoke(
        app,
        ["resolve", MESH_DIR, "--region", conflict_reg["region_id"], "--theirs", "--json"],
    )
    assert reg_res.exit_code == 0, reg_res.output
    reg_payload = json.loads(reg_res.output)
    cid = reg_payload["mesh_merge"]["groups"][0]["candidate_id"]
    assert cid is not None

    no_cid = runner.invoke(app, ["merge", "--accept-auto", "--json"])
    assert no_cid.exit_code == 2

    acc = runner.invoke(app, ["merge", "--accept-auto", "--candidate", cid, "--json"])
    assert acc.exit_code == 0, acc.output
    acc_data = json.loads(acc.output)
    assert acc_data["status"] == "merged"
    assert acc_data["pending"] is False
    assert acc_data["published_snapshot"] is not None
    assert repo.pending_mesh_merge() is None


def test_cli_whole_mesh_from_dir_regenerate_and_pull_merge(tmp_path, monkeypatch):
    work_a = tmp_path / "repo_a"
    remote_dir = tmp_path / "remote"
    repo, pts, tets = _setup_repo(work_a, auto_merge="review")
    monkeypatch.chdir(work_a)

    repo.branch_create("side")
    repo.checkout("side")
    s_pts = list(pts)
    s_pts[10] = (s_pts[10][0] + 1.0 / 64.0, s_pts[10][1], s_pts[10][2])
    _write_points(work_a / MESH_DIR, s_pts)
    repo.add(["."])
    repo.commit("Side edit", author="Eng")

    repo.checkout("main")
    m_pts = list(pts)
    m_pts[0] = (m_pts[0][0] - 1.0 / 64.0, m_pts[0][1], m_pts[0][2])
    _write_points(work_a / MESH_DIR, m_pts)
    repo.add(["."])
    repo.commit("Main edit", author="Eng")

    res = runner.invoke(app, ["merge", "side", "--json"])
    assert res.exit_code == 0, res.output
    assert json.loads(res.output)["pending"] is True

    regen = runner.invoke(app, ["merge", "--regenerate", "--group", MESH_DIR, "--json"])
    assert regen.exit_code == 0, regen.output
    assert json.loads(regen.output)["status"] == "plugin_unavailable"

    alt_dir = tmp_path / "replacement_mesh"
    _write_tet_mesh(alt_dir, m_pts, tets)
    adopted = runner.invoke(app, ["resolve", MESH_DIR, "--from-dir", str(alt_dir), "--json"])
    assert adopted.exit_code == 0, adopted.output
    assert json.loads(adopted.output)["mesh_merge"]["groups"][0]["identity"] == "manual_adoption"

    whole = runner.invoke(app, ["resolve", MESH_DIR, "--ours", "--whole-mesh", "--json"])
    assert whole.exit_code == 0, whole.output
    cont = runner.invoke(app, ["merge", "--continue", "--json"])
    assert cont.exit_code == 0, cont.output
    assert json.loads(cont.output)["status"] == "merged"

    origin_dir = tmp_path / "origin_bare"
    origin_dir.mkdir()
    remote_repo = TalosRepository.init(remote_dir, offline=False)
    remote_repo.config_set("merge.mesh.authoritative_paths", MESH_DIR)
    remote_repo.remote_add("origin", str(origin_dir))
    _write_tet_mesh(remote_dir / MESH_DIR, pts, tets)
    remote_repo.add(["."])
    remote_repo.commit("Remote base", author="Eng")
    push_remote(remote_repo, "origin", branch="main")

    clone_dir = tmp_path / "clone"
    clone, _ = clone_remote(str(origin_dir), clone_dir, branch="main")
    clone.config_set("merge.mesh.authoritative_paths", MESH_DIR)
    clone.config_set("merge.mesh.auto_merge", "review")

    r_edit = list(pts)
    r_edit[10] = (r_edit[10][0] + 1.0 / 64.0, r_edit[10][1], r_edit[10][2])
    _write_points(remote_dir / MESH_DIR, r_edit)
    remote_repo.add(["."])
    remote_repo.commit("Remote right edit", author="Eng")
    push_remote(remote_repo, "origin", branch="main")

    c_edit = list(pts)
    c_edit[0] = (c_edit[0][0] - 1.0 / 64.0, c_edit[0][1], c_edit[0][2])
    _write_points(clone_dir / MESH_DIR, c_edit)
    clone.add(["."])
    clone.commit("Clone left edit", author="Eng")

    pull_rep = pull_remote(clone, "origin", branch="main", merge=True)
    assert pull_rep["merge_report"]["schema_version"] == 2
    assert pull_rep["merge_report"]["pending"] is True
    assert pull_rep["merge_report"]["mesh_merge"]["source_ref"] == "refs/remotes/origin/main"
