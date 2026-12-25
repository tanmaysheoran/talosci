"""Integration tests for native 3D scene rendering, fallbacks, STEP P21, and companions."""

import base64
import io
import itertools
import json
import struct
import zipfile
import zlib

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository, _native
from talos_ci.cad_tools import cad_capabilities, make_step_box_bytes
from talos_ci.server import ServerSettings, create_app, format_native

BASE = "/api/repos/engineering/formats"
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
NEEDS_NATIVE = pytest.mark.skipif(
    not hasattr(_native, "_design_preview_png"), reason="Native preview binding unavailable",
)
BREP_V1 = (
    "DBRep_DrawableShape\nCASCADE Topology V1, (c) Matra-Datavision\n"
    "Locations 1\n1 1 0 0 10 0 1 0 0 0 0 1 0\n"
    "Curve2ds 0\nCurves 0\nPolygon3D 0\nPolygonOnTriangulations 0\n"
    "Surfaces 1\n1 0 0 0 0 0 1 1 0 0\n"
    "Triangulations 1\n3 1 0\n0.1\n0 0 0 2 0 0 0 2 0\n1 2 3\n"
    "TShapes 2\nFa 1 1e-07 1 0 2 1 0101100 *\nSh 0101100 +2 0 *\n+1 1\n"
)


def _zip(entries):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, data in entries:
            zf.writestr(name, data)
    return buf.getvalue()


def _png():
    def ch(k, b):
        return struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b))

    return (
        PNG_MAGIC + ch(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
        + ch(b"IDAT", zlib.compress(b"\0\x20\x80\xe0")) + ch(b"IEND", b"")
    )


def _fcstd():
    doc = (
        '<Document SchemaVersion="4"><Objects><Object type="Part::Feature" name="Plate" id="1"/>'
        '</Objects><ObjectData><Object name="Plate"><Properties><Property name="Shape">'
        '<Part file="v1.brp"/></Property></Properties></Object></ObjectData></Document>'
    )
    return _zip([("Document.xml", doc.encode()), ("v1.brp", BREP_V1.encode())])


def _cfb(files):
    end, none = 0xFFFFFFFE, 0xFFFFFFFF
    nodes = [("Root Entry", 5, [none, none, none, end, 0])]
    dirs, kids, sectors, fat = {}, {}, bytearray(), []

    def alloc(data):
        if not data:
            return end
        first, count = len(fat), (len(data) + 511) // 512
        for i in range(count):
            blk = bytearray(512)
            part = data[i * 512 : (i + 1) * 512]
            blk[: len(part)] = part
            sectors.extend(blk)
            fat.append(end if i + 1 == count else first + i + 1)
        return first

    for path, data in files:
        parts, parent = path.split("/"), 0
        for d in parts[:-1]:
            if (parent, d) not in dirs:
                dirs[(parent, d)] = len(nodes)
                kids.setdefault(parent, []).append(len(nodes))
                nodes.append((d, 1, [none, none, none, 0, 0]))
            parent = dirs[(parent, d)]
        kids.setdefault(parent, []).append(len(nodes))
        nodes.append((parts[-1], 2, [none, none, none, alloc(data), len(data)]))
    for p, ch in kids.items():
        nodes[p][2][2] = ch[0]
        for a, b in itertools.pairwise(ch):
            nodes[a][2][1] = b
    directory = bytearray()
    for name, kind, (l, r, c, st, sz) in nodes:
        ent, raw = bytearray(128), name.encode("utf-16le") + b"\0\0"
        ent[: len(raw)] = raw
        struct.pack_into("<H", ent, 64, len(raw))
        ent[66:68] = bytes((kind, 1))
        for off, val in ((68, l), (72, r), (76, c), (116, st), (120, sz)):
            struct.pack_into("<I", ent, off, val)
        directory.extend(ent)
    dir_start, fat_sec = alloc(bytes(directory)), len(fat)
    fat.append(0xFFFFFFFD)
    raw_fat = struct.pack(f"<{len(fat)}I", *fat).ljust(512, b"\xff")
    hdr = bytearray(512)
    hdr[:8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
    for off, val in ((24, 0x3E), (26, 3), (28, 0xFFFE), (30, 9), (32, 6)):
        struct.pack_into("<H", hdr, off, val)
    hdr[76:512] = b"\xff" * 436
    for off, val in ((44, 1), (48, dir_start), (60, end), (68, end), (76, fat_sec)):
        struct.pack_into("<I", hdr, off, val)
    return bytes(hdr + sectors + raw_fat)


def _sldprt_3d(name="Bracket"):
    raw = name.encode("ascii")
    dl = (
        b"SWDL" + struct.pack("<HHH", 1, 0, len(raw)) + raw + struct.pack("<I", 3)
        + struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0) + struct.pack("<4I", 3, 0, 1, 2)
    )
    return _cfb([("ISolidWorksInformation.xml", b"<sw/>"), ("Contents/DisplayLists", dl)])


def _mb(wide=False):
    def ch(tag, p):
        hdr = tag + (b"\0\0\0\0" + struct.pack(">Q", len(p)) if wide else struct.pack(">I", len(p)))
        body = hdr + p
        return body + b"\0" * (-len(body) % (8 if wide else 4))

    def grp(kind, kids):
        return ch(b"FOR8" if wide else b"FOR4", kind + b"".join(kids))

    head = grp(b"HEAD", [
        ch(b"VERS", b"2025"), ch(b"LUNI", b"m"), ch(b"AUNI", b"deg"), ch(b"FINF", b"a\0t\0"),
    ])
    mesh = grp(b"DMSH", [
        ch(b"CREA", b"\0polyMesh\0"), ch(b"VTBF", struct.pack(">9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)),
        ch(b"POLY", struct.pack(">4I", 3, 0, 1, 2)),
    ])
    return grp(b"Maya", [head, mesh])


def _f3d_stl():
    stl = bytes(80) + struct.pack("<I12fH", 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0)
    return _zip([("Manifest.dat", b"FusionDocType"), ("Mesh.BlobParts/cache.stl", stl)])


def _blend():
    prims = [("void", 0), ("char", 1), ("int", 4), ("float", 4)]
    structs = [
        ("ID", [("void", "*lib"), ("char", "name[66]")]),
        ("CustomDataLayer", [("int", "type"), ("char", "name[64]"), ("void", "*data")]),
        ("CustomData", [("CustomDataLayer", "*layers"), ("int", "totlayer")]),
        ("Object", [
            ("ID", "id"), ("int", "type"), ("void", "*data"), ("Material", "**mat"),
            ("char", "*matbits"), ("int", "totcol"), ("float", "object_to_world[4][4]"),
        ]),
        ("Mesh", [
            ("ID", "id"), ("Material", "**mat"), ("CustomData", "vdata"), ("CustomData", "ldata"),
            ("CustomData", "pdata"), ("int", "*face_offset_indices"), ("int", "verts_num"),
            ("int", "faces_num"), ("int", "corners_num"), ("int", "totcol"),
        ]),
        ("Material", [("ID", "id")]),
    ]
    sidx, lens = {n: i for i, (n, _) in enumerate(structs)}, dict(prims)

    def decl(raw):
        n = 1
        for p in raw.lstrip("*(").split("[")[1:]:
            n *= int(p.rstrip("]"))
        return n, raw.startswith(("*", "("))

    for name, fields in structs:
        lens[name] = sum((8 if decl(d)[1] else lens[t]) * decl(d)[0] for t, d in fields)
    types = [(n, lens[n]) for n, _ in prims + [(s, 0) for s, _ in structs]]
    names = sorted({f for _, fs in structs for _, f in fs})
    tid = {n: i for i, (n, _) in enumerate(types)}

    def strs(items):
        raw = struct.pack("<I", len(items)) + b"".join(s.encode() + b"\0" for s in items)
        return raw + b"\0" * (-len(raw) % 4)

    dna = bytearray(b"SDNANAME" + strs(names) + b"TYPE" + strs([n for n, _ in types]) + b"TLEN")
    dna.extend(struct.pack(f"<{len(types)}H", *(sz for _, sz in types)))
    dna.extend(b"\0" * (-len(dna) % 4) + b"STRC" + struct.pack("<I", len(structs)))
    for name, fields in structs:
        dna.extend(struct.pack("<HH", tid[name], len(fields)))
        for ft, fn in fields:
            dna.extend(struct.pack("<HH", tid[ft], names.index(fn)))

    def fx(text, sz):
        return text.encode("ascii")[: sz - 1].ljust(sz, b"\0")

    def blk(code, addr, idx, cnt, body):
        return code + struct.pack("<IQII", len(body), addr, idx, cnt) + body

    def lyr(addr, da, ty, name):
        return blk(b"DATA", addr, sidx["CustomDataLayer"], 1,
                   struct.pack("<I", ty) + fx(name, 64) + struct.pack("<Q", da))

    mat4 = struct.pack("<16f", 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
    obj = struct.pack("<Q", 0) + fx("OBPlate", 66) + struct.pack("<IQQQI", 1, 10, 0, 0, 0) + mat4
    mesh = (
        struct.pack("<Q", 0) + fx("MEMesh", 66) + struct.pack("<QQIQIQI", 0, 12, 1, 14, 1, 0, 0)
        + struct.pack("<QIIII", 18, 3, 1, 3, 0)
    )
    return b"".join([
        b"BLENDER-v402", blk(b"OB\0\0", 1, sidx["Object"], 1, obj),
        blk(b"ME\0\0", 10, sidx["Mesh"], 1, mesh), lyr(12, 13, 48, "position"),
        lyr(14, 15, 11, ".corner_vert"),
        blk(b"DATA", 13, 0, 1, struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)),
        blk(b"DATA", 15, 0, 1, struct.pack("<3i", 0, 1, 2)),
        blk(b"DATA", 18, 0, 1, struct.pack("<2i", 0, 3)),
        blk(b"DNA1", 2, 0, 1, bytes(dna)), blk(b"ENDB", 0, 0, 0, b""),
    ])


def _cdb():
    pts = [
        (0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (2, 0, 0), (3, 0, 0), (2, 1, 0),
        (2, 0, 1), (2.5, 0, 0), (2.5, 0.5, 0), (2, 0.5, 0), (2, 0, 0.5), (2.5, 0, 0.5), (2, 0.5, 0.5),
    ]
    rows = ["/UNITS,SI", "ET,1,SHELL181", "ET,2,SOLID92", "NBLOCK,6,SOLID,14,14", "(3i8,6e16.9)"]
    rows += [f"{i:8}{0:8}{0:8}{x:16.9E}{y:16.9E}{z:16.9E}" for i, (x, y, z) in enumerate(pts, 1)]
    rows += ["      -1", "EBLOCK,19,SOLID,2,2", "(19i8)"]
    rows.append("".join(f"{v:8}" for v in [1, 1, 1, 1, 0, 0, 0, 0, 4, 0, 1, 1, 2, 3, 4]))
    rows.append("".join(f"{v:8}" for v in [2, 2, 1, 1, 0, 0, 0, 0, 10, 0, 2, 5, 6, 7, 8, 9, 10, 11, 12]))
    rows += ["".join(f"{v:8}" for v in [13, 14]), "      -1"]
    return ("\n".join(rows) + "\n").encode("ascii")


def _glb():
    model = {
        "asset": {"version": "2.0"}, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                       "min": [0, 0, 0], "max": [1, 1, 0]}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}], "buffers": [{"byteLength": 36}],
    }
    js = json.dumps(model).encode()
    js += b" " * (-len(js) % 4)
    coords = struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)
    body = struct.pack("<I4s", len(js), b"JSON") + js + struct.pack("<I4s", len(coords), b"BIN\0") + coords
    return struct.pack("<4sII", b"glTF", 2, len(body) + 12) + body


def _commit(repo, paths):
    for rel, data in paths.items():
        target = repo.root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
    repo.add(list(paths))
    return repo.commit("Native 3D fixture")


def _scene(client, path):
    return client.get(f"{BASE}/scene", params={"path": path, "rev": "HEAD"})


@pytest.fixture
def project(tmp_path):
    data_dir = tmp_path / "data"
    repo = TalosRepository.init(data_dir / "repos" / "engineering")
    app = create_app(ServerSettings(data_dir=data_dir))
    with TestClient(app, base_url="https://talos.test") as client:
        yield repo, client


@NEEDS_NATIVE
def test_native_3d_formats_and_previews(project):
    repo, client = project
    preview, f3d, blend = _png(), _f3d_stl(), _blend()
    _commit(repo, {
        "part.FCStd": _fcstd(), "bracket.SLDPRT": _sldprt_3d("Bracket"),
        "preview.sldprt": _cfb([("ISolidWorksInformation.xml", b"<sw/>"), ("PreviewPNG", preview)]),
        "assy.sldasm": _cfb([("Header2", b"bracket.SLDPRT\0\0")]),
        "drawing.slddrw": _cfb([("swXmlContents", b"<drw/>"), ("PreviewPNG", preview)]),
        "maya32.mb": _mb(False), "maya64.mb": _mb(True), "design.f3d": f3d,
        "archive.f3z": _zip([("alpha.f3d", f3d)]), "model.blend": blend,
        "model.blend1": blend, "mesh.cdb": _cdb(),
    })
    for path, fmt, axis in (
        ("part.FCStd", "native/freecad", "z"), ("bracket.SLDPRT", "native/solidworks-part", "y"),
        ("maya32.mb", "native/maya-binary", "y"), ("maya64.mb", "native/maya-binary", "y"),
        ("design.f3d", "native/fusion-design", "y"), ("archive.f3z", "native/fusion-archive", "y"),
        ("model.blend", "native/blender", "z"), ("model.blend1", "native/blender", "z"),
        ("mesh.cdb", "ansys/mapdl-cdb-archive", "z"),
    ):
        resp = _scene(client, path)
        assert resp.status_code == 200, (path, resp.text)
        body = resp.json()
        assert body["format_id"] == fmt and body["geometry"]["indices"]
        if axis is not None:
            assert body["up_axis"] == axis
    assy = _scene(client, "assy.sldasm")
    assert assy.status_code == 200, assy.text
    assert assy.json()["format_id"] == "native/solidworks-assembly"
    assert assy.json()["geometry"]["indices"]
    assert any("identity assembly placement" in w for w in assy.json()["warnings"])
    for path in ("preview.sldprt", "drawing.slddrw"):
        resp = _scene(client, path)
        assert resp.status_code == 200, (path, resp.text)
        assert base64.b64decode(resp.json()["image_png"]).startswith(PNG_MAGIC)


def test_step_p21_scene_and_optional_dependency(project, monkeypatch):
    repo, client = project
    _commit(repo, {"box.p21": make_step_box_bytes("Box", 0, 0, 0, 10, 20, 30)})
    if cad_capabilities()["step_enabled"]:
        resp = _scene(client, "box.p21")
        assert resp.status_code == 200, resp.text
        body = resp.json()
        assert (body["format_id"], body["units"], body["up_axis"]) == ("cad/step", "mm", "z")
        assert body["geometry"]["indices"]
    monkeypatch.setattr(format_native, "cad_capabilities", lambda: {"step_enabled": False})
    missing = _scene(client, "box.p21")
    assert missing.status_code == 422 and "talosci[cad]" in missing.json()["detail"]


@NEEDS_NATIVE
@pytest.mark.parametrize("path,data", [
    ("part.FCStd", _fcstd()), ("part.sldprt", _sldprt_3d()), ("scene.mb", _mb()),
])
def test_companion_overrides_native_and_rejects_tampering(project, path, data):
    repo, client = project
    _commit(repo, {path: data, "exports/out.glb": _glb()})
    hashes = {
        e["path"]: repo.get_artifact(e["artifact_id"])["content_hash"]
        for e in repo.snapshot_tree("HEAD")["entries"]
    }
    link = {
        "schema": "talos.preview-link.v1", "source_hash": hashes[path],
        "glb_path": "exports/out.glb", "glb_hash": hashes["exports/out.glb"],
    }
    _commit(repo, {f"{path}.talos-preview.json": json.dumps(link).encode()})
    ok = _scene(client, path)
    assert ok.status_code == 200 and ok.json()["glb_path"] == "exports/out.glb"
    _commit(repo, {"exports/out.glb": _glb() + b"\0\0\0\0"})
    bad = _scene(client, path)
    assert bad.status_code == 422 and "hash" in bad.json()["detail"]
