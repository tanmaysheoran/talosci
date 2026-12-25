"""Exercise snapshot-bound format routes with synthetic engineering files."""

import base64
import builtins
import io
import json
import stat
import struct
import zipfile
import zlib

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository, _native
from talos_ci.server import ServerSettings, create_app, formats

BASE = "/api/repos/engineering/formats"
WRITE = {"X-Talos-Request": "1"}
MAGIC = b"\x89PNG\r\n\x1a\n"
COMPONENT_ID = "12345678-1234-4abc-8234-012345678901"
MAYA = b'//Maya ASCII 2020 scene\nrequires maya "2020";\ncurrentUnit -l centimeter;\n'


def _png_chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def _fusion(*, member=None, pixels=b"\0\xff\0\0", valid_manifest=True):
    images = (
        MAGIC + _png_chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
        + _png_chunk(b"IDAT", zlib.compress(pixels)) + _png_chunk(b"IEND", b"")
    )
    archive = io.BytesIO()
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        manifest = b"\r\0\0\0FusionDocType\x04\0\0\0.\0f\x003\0d\0"
        z.writestr("Manifest.dat", manifest if valid_manifest else b"not Fusion")
        z.writestr("Asset/Manifest.dat", "FusionAssetName".encode("utf-16le"))
        z.writestr("Asset/Design1/BulkStream.dat", b"\r\0\0\0AssetSettings")
        z.writestr(
            "Asset/Design1/MetaStream.dat", b"\x06\0\0\0Design\x09\0\0\0Component"
            + b"\0\0\0\0$\0\0\0" + COMPONENT_ID.encode("ascii"),
        )
        z.writestr("Asset/Previews/small.png", images)
        if member is not None:
            z.writestr(member, b"ignore me")
    return archive.getvalue()


def _glb(*, external=False):
    model = {
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                       "min": [0, 0, 0], "max": [1, 1, 0]}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "buffers": [{"byteLength": 36, **({"uri": "https://invalid.test/m.bin"} if external else {})}],
    }
    as_json = json.dumps(model).encode()
    as_json += b" " * (-len(as_json) % 4)
    coords = struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)
    body = struct.pack("<I4s", len(as_json), b"JSON") + as_json
    body += struct.pack("<I4s", len(coords), b"BIN\0") + coords
    return struct.pack("<4sII", b"glTF", 2, len(body) + 12) + body


def _commit(repo, paths):
    for path, data in paths.items():
        target = repo.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
    repo.add(list(paths))
    return repo.commit("Engineering files")


def _hashes(repo, rev):
    return {
        entry["path"]: repo.get_artifact(entry["artifact_id"])["content_hash"]
        for entry in repo.snapshot_tree(rev)["entries"]
    }


def _attach(repo, source, target, kind, *, overrides=None):
    hashes = _hashes(repo, "HEAD")
    key = "preview" if kind == "glb" else "case"
    link = {
        "schema": f"talos.{key}-link.v1", "source_hash": hashes[source],
        f"{kind}_path": target, f"{kind}_hash": hashes[target],
    }
    link.update(overrides or {})
    return _commit(repo, {f"{source}.talos-{key}.json": json.dumps(link).encode()})


@pytest.fixture
def project(tmp_path):
    data_dir = tmp_path / "data"
    repo = TalosRepository.init(data_dir / "repos" / "engineering")
    app = create_app(ServerSettings(data_dir=data_dir))
    with TestClient(app, base_url="https://talos.test") as client:
        yield repo, client


def _scene(client, path, *, rev="HEAD"):
    return client.get(f"{BASE}/scene", params={"path": path, "rev": rev})


def test_fusion_image_only_and_snapshot_pinning(project):
    repo, client = project
    first = _commit(repo, {"part.f3d": _fusion()})
    _commit(repo, {"part.f3d": b"new branch content"})
    assert _scene(client, "part.f3d", rev="main").status_code == 422
    response = _scene(client, "part.f3d", rev=first)
    assert response.status_code == 200, response.text
    result = response.json()
    assert (result["schema"], result["snapshot"], result["format_id"]) == (
        "talos.scene.v1", first, "native/fusion-design",
    )
    assert result["content_hash"] == _hashes(repo, first)["part.f3d"]
    assert "geometry" not in result
    assert result["objects"][0]["properties"]["Representation"] == "Image only"
    assert result["objects"][0]["properties"]["Archive entries"] == 5
    assert result["objects"][2]["properties"]["Component ID"] == COMPONENT_ID
    assert base64.b64decode(result["image_png"]).startswith(MAGIC)


def test_glb_companion_checks_both_hashes_and_embedded_bytes(project):
    repo, client = project
    _commit(repo, {"part.f3d": _fusion(), "exports/part.glb": _glb()})
    bound = _attach(repo, "part.f3d", "exports/part.glb", "glb")
    response = _scene(client, "part.f3d")
    assert response.status_code == 200, response.text
    assert response.json()["glb_path"] == "exports/part.glb"
    assert response.json()["snapshot"] == bound

    _commit(repo, {"exports/part.glb": _glb(external=True)})
    assert "hash" in _scene(client, "part.f3d").json()["detail"]
    _attach(repo, "part.f3d", "exports/part.glb", "glb")
    response = _scene(client, "part.f3d")
    assert response.status_code == 422 and "embed" in response.json()["detail"]

    _commit(repo, {"part.f3d": _fusion(member="also-safe")})
    assert "source content hash" in _scene(client, "part.f3d").json()["detail"]
    _attach(repo, "part.f3d", "exports/part.glb", "glb",
            overrides={"glb_path": "../exports/part.glb"})
    assert _scene(client, "part.f3d").status_code == 422
    assert _scene(client, "part.f3d", rev=bound).status_code == 200


def test_scene_rejects_unsafe_files_and_checks_limit_before_read(project, monkeypatch):
    repo, client = project
    _commit(repo, {"part.f3d": _fusion(), "bad.f3d": _fusion(member="../outside")})
    (repo.root / "link.f3d").symlink_to("part.f3d")
    (repo.root / "executable.f3d").write_bytes(_fusion())
    (repo.root / "executable.f3d").chmod(stat.S_IRWXU)
    repo.add(["link.f3d", "executable.f3d"])
    repo.commit("Other file modes")

    for path, status in (
        ("../part.f3d", 422), ("/part.f3d", 422), ("a//part.f3d", 422),
        ("a\\part.f3d", 422), (".talos/HEAD", 422), ("link.f3d", 422),
        ("executable.f3d", 422), ("unknown.f3d", 404), ("bad.f3d", 422),
    ):
        assert _scene(client, path).status_code == status, path
    assert _scene(client, "part.f3d", rev="unknown").status_code == 404

    def unexpected_read(*args):
        pytest.fail("Oversized scene called the byte reader")

    monkeypatch.setattr(formats, "MAX_INPUT", 1)
    monkeypatch.setattr(TalosRepository, "read_artifact", unexpected_read)
    assert _scene(client, "part.f3d").status_code == 413


@pytest.mark.parametrize("archive", [
    _fusion(pixels=b"\0\xff\0\0\xff"), _fusion(valid_manifest=False),
])
def test_fusion_rejects_invalid_preview_or_format(project, archive):
    repo, client = project
    _commit(repo, {"part.f3d": archive})
    assert _scene(client, "part.f3d").status_code == 422


def test_format_inspection_uses_real_native_report_when_available(project):
    repo, client = project
    first = _commit(repo, {"model.ma": MAYA})
    _commit(repo, {"model.ma": b"other content"})
    response = client.get(f"{BASE}/inspect", params={"path": "model.ma", "rev": first})
    if not hasattr(repo._native, "inspect_format_json"):
        assert response.status_code == 422
        assert "newer TalosCI" in response.json()["detail"]
        return
    assert response.status_code == 200, response.text
    report = response.json()
    assert report["schema"] == "talos.inspection.v1"
    assert (report["path"], report["snapshot"]) == ("model.ma", first)
    assert report["content_hash"] == _hashes(repo, first)["model.ma"]


def test_hosted_formats_require_authentication_and_project_membership(tmp_path, distributions):
    data_dir = tmp_path / "host"
    repo = TalosRepository.init(data_dir / "repos" / "engineering")
    _commit(repo, {"part.f3d": _fusion()})
    distributions.install("fixture_auth", {
        "talos_ci.auth_providers": {"fixture-password": "talos_ci.server.accounts:Accounts"},
    })
    app = create_app(
        ServerSettings(data_dir=data_dir, accounts_enabled=True, auth_provider="fixture-password")
    )
    accounts = app.state.accounts
    accounts.add_user("reader", "the reader password")
    accounts.add_user("admin", "the admin password", admin=True)
    with TestClient(app, base_url="https://talos.test") as client:
        assert _scene(client, "part.f3d").status_code == 401
        assert client.get(f"{BASE}/inspect", params={"path": "part.f3d"}).status_code == 401
        for user in ("reader", "admin"):
            login = client.post("/api/session", headers=WRITE, json={
                "username": user, "password": f"the {user} password",
            })
            assert login.status_code == 200
            assert _scene(client, "part.f3d").status_code == (403 if user == "reader" else 200)
            assert client.delete("/api/session", headers=WRITE).status_code == 200


def test_native_scene_unavailable_without_binding(project, monkeypatch):
    repo, client = project
    _commit(repo, {"model.cdb": b"plain text is not a coded database"})
    monkeypatch.delattr(_native, "_design_scene", raising=False)
    result = _scene(client, "model.cdb")
    assert result.status_code == 422
    assert "no native design scene reader" in result.json()["detail"]


def test_scene_keeps_the_original_tree_if_the_branch_moves_during_the_request(project, monkeypatch):
    repo, client = project
    first = _commit(repo, {"part.f3d": _fusion()})
    resolve = TalosRepository.get_snapshot

    def move_branch(self, rev):
        snapshot = resolve(self, rev)
        if rev == "main":
            _commit(repo, {"part.f3d": b"new branch content"})
        return snapshot

    monkeypatch.setattr(TalosRepository, "get_snapshot", move_branch)
    result = _scene(client, "part.f3d", rev="main")
    assert result.status_code == 200, result.text
    assert result.json()["snapshot"] == first
    assert resolve(repo, "main")["id"] != first


@pytest.mark.skipif(not hasattr(_native, "_design_scene"), reason="Native scene binding unavailable")
def test_native_scene_uses_validated_maya_without_inspection(project, monkeypatch):
    repo, client = project
    maya = MAYA + b"""
createNode transform -n "panel";
createNode mesh -n "panelShape" -p "panel";
setAttr ".vt[0:2]" -type "float3" 0 0 0 1 0 0 0 1 0;
setAttr ".ed[0:2]" 0 1 0 1 2 0 2 0 0;
setAttr ".fc[0]" -type "polyFaces" f 3 0 1 2;
createNode standardSurface -n "red";
setAttr ".bc" -type "float3" 1 0 0;
createNode shadingEngine -n "redSG";
connectAttr "red.oc" "redSG.ss";
connectAttr "panelShape.iog" "redSG.dsm" -na;
"""
    first = _commit(repo, {"scene.ma": maya, "invalid.ma": b"not Maya"})

    def unexpected_inspection(*args):
        pytest.fail("The native scene endpoint depends on the inspection reader")

    monkeypatch.setattr(formats, "inspect_format", unexpected_inspection)
    response = _scene(client, "scene.ma")
    assert response.status_code == 200, response.text
    view = response.json()
    assert view["snapshot"] == first and view["format_id"] == "native/maya-ascii"
    assert view["units"] == "cm"
    assert view["objects"][0]["material"] == "red"
    assert view["geometry"]["vertex_colors"] == [1, 0, 0] * 3
    assert _scene(client, "invalid.ma").status_code == 422


def test_optional_fluent_provider_is_reported_as_unavailable(project, monkeypatch):
    repo, client = project
    _commit(repo, {"model.cas.h5": b"\x89HDF\r\n\x1a\n"})
    original_import = builtins.__import__

    def without_h5py(name, *args, **kwargs):
        if name == "h5py":
            raise ModuleNotFoundError("h5py")
        return original_import(name, *args, **kwargs)

    monkeypatch.setattr(builtins, "__import__", without_h5py)
    response = _scene(client, "model.cas.h5")
    assert response.status_code == 422
    assert "talosci[fluent]" in response.json()["detail"]


def test_scene_bounds_serialized_json(project, monkeypatch):
    repo, client = project
    _commit(repo, {"part.f3d": _fusion()})
    monkeypatch.setattr(formats, "MAX_JSON", 100)
    response = _scene(client, "part.f3d")
    assert response.status_code == 413
    assert "JSON byte limit" in response.json()["detail"]
