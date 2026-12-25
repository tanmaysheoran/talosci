import io
import math
import subprocess
import zipfile

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository, _native, _optional
from talos_ci.server import ServerSettings, create_app, format_freecad
from talos_ci.server.format_scene import SceneError

_UNCACHED_FACE = b"""CASCADE Topology V1, (c) Matra-Datavision
Locations 0
Triangulations 0
TShapes 1
Fa 1 1e-07 1 0 0101100 *
+1 0
"""


def _fcstd(member_bytes, member="body.brp", visible=True):
    doc = f"""
    <Document SchemaVersion="4"><Objects>
      <Object type="App::Part" name="Assembly"/>
      <Object type="PartDesign::Body" name="Body"/>
      <Object type="PartDesign::Pocket" name="Tip"/>
    </Objects><ObjectData>
      <Object name="Assembly"><Properties>
        <Property name="Placement"><PropertyPlacement Px="20" Py="0" Pz="0" Q3="1"/></Property>
        <Property name="Group"><LinkList><Link value="Body"/></LinkList></Property>
      </Properties></Object>
      <Object name="Body"><Properties>
        <Property name="Label"><String value="Drilled body"/></Property>
        <Property name="Placement"><PropertyPlacement Px="3" Py="0" Pz="0" Q3="1"/></Property>
        <Property name="Tip"><Link value="Tip"/></Property>
        <Property name="Shape"><Part file="{member}"/></Property>
      </Properties></Object>
      <Object name="Tip"><Properties><Property name="Shape"><Part file="tip.brp"/></Property>
      </Properties></Object>
    </ObjectData></Document>
    """
    gui = f"""
    <GuiDocument><ViewProviderData><ViewProvider name="Body"><Properties>
      <Property name="Visibility"><Bool value="{str(visible).lower()}"/></Property>
      <Property name="ShapeColor"><PropertyColor value="4278190335"/></Property>
    </Properties></ViewProvider></ViewProviderData></GuiDocument>
    """
    result = io.BytesIO()
    with zipfile.ZipFile(result, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Document.xml", doc)
        archive.writestr("GuiDocument.xml", gui)
        archive.writestr(member, member_bytes)
        archive.writestr("tip.brp", b"not a shape")
    return result.getvalue()


def _analytic_member():
    pytest.importorskip("resource")
    pytest.importorskip("OCP")
    from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
    from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder
    from OCP.BRepTools import BRepTools
    from OCP.gp import gp_Ax2, gp_Dir, gp_Pnt, gp_Trsf, gp_Vec
    from OCP.TopLoc import TopLoc_Location

    block = BRepPrimAPI_MakeBox(10, 8, 6).Shape()
    axis = gp_Ax2(gp_Pnt(5, 4, -1), gp_Dir(0, 0, 1))
    drill = BRepPrimAPI_MakeCylinder(axis, 2, 8).Shape()
    transform = gp_Trsf()
    transform.SetTranslation(gp_Vec(3, 0, 0))
    drilled = BRepAlgoAPI_Cut(block, drill).Shape().Moved(TopLoc_Location(transform))
    data = io.BytesIO()
    BRepTools.Write_s(drilled, data)
    assert b"Triangulations 0" in data.getvalue()
    return data.getvalue()


def test_workbench_tessellates_uncached_freecad_body(tmp_path):
    data = _fcstd(_analytic_member())
    with pytest.raises(ValueError, match=r"no_3d_geometry: FreeCAD analytic BRep"):
        _native._design_scene("fcstd", data)

    repo = TalosRepository.init(tmp_path / "repos" / "engineering")
    (repo.root / "body.FCStd").write_bytes(data)
    repo.add(["body.FCStd"])
    repo.commit("Analytic BRep fixture")
    app = create_app(ServerSettings(data_dir=tmp_path))
    with TestClient(app, base_url="https://talos.test") as client:
        response = client.get("/api/repos/engineering/formats/scene", params={"path": "body.FCStd"})
    assert response.status_code == 200, response.text
    scene = response.json()
    assert scene["format_id"] == "native/freecad"
    assert scene["units"] == "mm"
    assert scene["up_axis"] == "z"
    obj, = scene["objects"]
    assert obj["id"] == "Assembly::Body"
    assert obj["name"] == "Drilled body"
    assert obj["properties"]["geometry_source"] == "opencascade_brep"
    assert obj["properties"]["source_member"] == "body.brp"

    geometry = scene["geometry"]
    coords = geometry["positions"]
    assert (min(coords[::3]), max(coords[::3])) == pytest.approx((23, 33))
    assert geometry["vertex_colors"][:3] == [1.0, 0.0, 0.0]
    positions = list(zip(coords[::3], coords[1::3], coords[2::3], strict=True))
    indices = geometry["indices"]
    triangles = zip(indices[::3], indices[1::3], indices[2::3], strict=True)
    six_volume = 0.0
    for a, b, c in triangles:
        ax, ay, az = positions[a]
        bx, by, bz = positions[b]
        cx, cy, cz = positions[c]
        six_volume += ax * (by * cz - bz * cy) + ay * (bz * cx - bx * cz) + az * (bx * cy - by * cx)
    assert six_volume / 6 == pytest.approx(480 - 24 * math.pi, rel=0.005)


@pytest.mark.parametrize("member,visible", [("body.brp", False), ("../unsafe.brp", True)])
def test_freecad_does_not_tessellate_hidden_or_unsafe_members(member, visible):
    calls = []

    def kernel(member_bytes):
        calls.append(member_bytes)
        return []

    data = _fcstd(_UNCACHED_FACE, member=member, visible=visible)
    with pytest.raises(ValueError, match="contains no cached 3D shapes"):
        _native._design_scene("fcstd", data, tessellate=kernel)
    assert not calls


def test_freecad_rejects_out_of_range_tessellation_indices():
    calls = []

    def invalid(member):
        calls.append(member)
        return [([(0.0, 0.0, 0.0)], [(0, 1, 2)])]

    with pytest.raises(ValueError, match="no_3d_geometry"):
        _native._design_scene("fcstd", _fcstd(_UNCACHED_FACE), tessellate=invalid)
    assert calls == [_UNCACHED_FACE]


def test_freecad_missing_cad_is_actionable(monkeypatch):
    monkeypatch.setattr(_optional, "find_installation", lambda: object())
    monkeypatch.setattr(subprocess, "run", lambda *a, **kw: subprocess.CompletedProcess(a, 2))
    with pytest.raises(SceneError, match="talos install cad"):
        format_freecad.freecad_scene(b"")


def test_freecad_reports_unavailable_worker_limits(monkeypatch):
    monkeypatch.setattr(subprocess, "run", lambda *a, **kw: subprocess.CompletedProcess(a, 3))
    with pytest.raises(SceneError, match="require process CPU and address-space limits"):
        format_freecad.freecad_scene(b"")


def test_freecad_worker_timeout_is_recoverable(monkeypatch):
    def timeout(*args, **kwargs):
        raise subprocess.TimeoutExpired(args[0], kwargs["timeout"])

    with monkeypatch.context() as patch:
        patch.setattr(subprocess, "run", timeout)
        with pytest.raises(SceneError, match="time limit"):
            format_freecad.freecad_scene(b"")
    with pytest.raises(SceneError, match="could not be tessellated|require the optional|process CPU"):
        format_freecad.freecad_scene(b"not an archive")
