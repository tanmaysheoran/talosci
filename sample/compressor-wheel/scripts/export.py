import sys
import numpy as np
import trimesh
import cadquery as cq
from OCP.APIHeaderSection import APIHeaderSection_MakeHeader
from OCP.BRepBuilderAPI import BRepBuilderAPI_Copy
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.IFSelect import IFSelect_RetDone
from OCP.Interface import Interface_Static
from OCP.STEPControl import STEPControl_Writer, STEPControl_AsIs, STEPControl_Reader
from OCP.StlAPI import StlAPI_Writer
from OCP.TCollection import TCollection_HAsciiString
from OCP.TColStd import TColStd_HArray1OfInteger
import params
import wheel
from refine import split_long_edges

LINEAR_DEFLECTION_MM = 0.008
ANGULAR_DEFLECTION_RAD = 0.11
MAX_EDGE_MM = 1.5


def write_step(shape, path, name):
    writer = STEPControl_Writer()
    Interface_Static.SetCVal_s("write.step.unit", "MM")
    Interface_Static.SetCVal_s("write.step.product.name", name)
    writer.Transfer(shape.wrapped, STEPControl_AsIs)
    header = APIHeaderSection_MakeHeader(writer.Model())
    header.SetName(TCollection_HAsciiString(name))
    header.SetAuthorValue(1, TCollection_HAsciiString(""))
    header.SetOrganizationValue(1, TCollection_HAsciiString(""))
    header.SetAuthorisation(TCollection_HAsciiString(""))
    assert writer.Write(str(path)) == IFSelect_RetDone


def write_stl(shape, path):
    fresh = BRepBuilderAPI_Copy(shape.wrapped, True, False).Shape()
    BRepMesh_IncrementalMesh(fresh, LINEAR_DEFLECTION_MM, False, ANGULAR_DEFLECTION_RAD, True)
    writer = StlAPI_Writer()
    writer.ASCIIMode = False
    assert writer.Write(fresh, str(path))
    mesh = trimesh.load_mesh(path)
    vertices, faces = split_long_edges(mesh.vertices, mesh.faces, MAX_EDGE_MM)
    trimesh.Trimesh(vertices, faces, process=False).export(path, file_type="stl")


def report(version):
    values = params.load(version)
    folder = params.folder(version)
    shape = wheel.build(values)
    write_step(shape.Solids()[0], folder / "wheel.step", values["part_name"])
    write_stl(shape.Solids()[0], folder / "wheel.stl")
    reader = STEPControl_Reader()
    reader.ReadFile(str(folder / "wheel.step"))
    reader.TransferRoots()
    back = cq.Shape.cast(reader.OneShape())
    mesh = trimesh.load_mesh(folder / "wheel.stl")
    box = shape.BoundingBox()
    print(version, "valid", back.isValid(), "solids", len(back.Solids()),
          "volume", round(back.Volume(), 1),
          "bbox", np.round([box.xlen, box.ylen, box.zlen], 2).tolist(),
          "zmin", round(box.zmin, 2), "tris", len(mesh.faces), "watertight", mesh.is_watertight,
          "winding", mesh.is_winding_consistent, "bodies", len(mesh.split(only_watertight=False)),
          "meshvol", round(mesh.volume, 1))


if __name__ == "__main__":
    for version in map(int, sys.argv[1:]):
        report(version)
