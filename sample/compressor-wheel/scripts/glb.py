import json
import struct
import sys
import numpy as np
import cadquery as cq
from OCP.BRep import BRep_Tool
from OCP.BRepBuilderAPI import BRepBuilderAPI_Copy
from OCP.BRepGProp import BRepGProp_Face
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.TopAbs import TopAbs_REVERSED
from OCP.TopLoc import TopLoc_Location
from OCP.gp import gp_Pnt, gp_Vec
import params
import wheel

LINEAR_DEFLECTION_MM = 0.024
ANGULAR_DEFLECTION_RAD = 0.126
BASE_COLOR = [0.56, 0.58, 0.61, 1.0]
ROUGHNESS = 0.36


def tessellate(shape):
    fresh = cq.Shape.cast(BRepBuilderAPI_Copy(shape.wrapped, True, False).Shape())
    BRepMesh_IncrementalMesh(fresh.wrapped, LINEAR_DEFLECTION_MM, False, ANGULAR_DEFLECTION_RAD, True)
    positions, normals, indices, offset = [], [], [], 0
    for face in fresh.Faces():
        location = TopLoc_Location()
        mesh = BRep_Tool.Triangulation_s(face.wrapped, location)
        transform = location.Transformation()
        reversed_face = face.wrapped.Orientation() == TopAbs_REVERSED
        surface = BRepGProp_Face(face.wrapped)
        points = np.array([mesh.Node(i).Transformed(transform).Coord()
                           for i in range(1, mesh.NbNodes() + 1)])
        triangles = np.array([mesh.Triangle(i).Get() for i in range(1, mesh.NbTriangles() + 1)]) - 1
        if reversed_face:
            triangles = triangles[:, [0, 2, 1]]
        corner = points[triangles]
        flat = np.cross(corner[:, 1] - corner[:, 0], corner[:, 2] - corner[:, 0])
        averaged = np.zeros_like(points)
        for k in range(3):
            np.add.at(averaged, triangles[:, k], flat)
        smooth = averaged.copy()
        for i in range(len(points)):
            uv = mesh.UVNode(i + 1)
            point, normal = gp_Pnt(), gp_Vec()
            surface.Normal(uv.X(), uv.Y(), point, normal)
            vector = np.array(normal.Coord())
            length = np.linalg.norm(vector)
            if length > 1e-9 and abs(vector @ averaged[i]) > 0.5 * length * np.linalg.norm(averaged[i]):
                smooth[i] = vector / length * np.sign(vector @ averaged[i])
        smooth /= np.maximum(np.linalg.norm(smooth, axis=1), 1e-12)[:, None]
        positions.append(points)
        normals.append(smooth)
        indices.append(triangles + offset)
        offset += len(points)
    return np.vstack(positions), np.vstack(normals), np.vstack(indices)


def y_up(v):
    return np.c_[v[:, 0], v[:, 2], -v[:, 1]].astype(np.float32)


def write(path, positions, normals, triangles, name):
    positions, normals = y_up(positions), y_up(normals)
    assert len(positions) < 65535
    blobs = [positions.tobytes(), normals.tobytes(), triangles.astype(np.uint16).tobytes()]
    views, offset = [], 0
    for blob, target in zip(blobs, (34962, 34962, 34963)):
        views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(blob), "target": target})
        offset += len(blob) + (-len(blob)) % 4
    binary = b"".join(blob + b"\0" * ((-len(blob)) % 4) for blob in blobs)
    document = {
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": name}],
        "meshes": [{"name": name, "primitives": [
            {"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0}]}],
        "materials": [{"name": "satin aluminium", "pbrMetallicRoughness": {
            "baseColorFactor": BASE_COLOR, "metallicFactor": 1.0, "roughnessFactor": ROUGHNESS}}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": len(positions), "type": "VEC3",
             "min": positions.min(0).tolist(), "max": positions.max(0).tolist()},
            {"bufferView": 1, "componentType": 5126, "count": len(normals), "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": triangles.size, "type": "SCALAR"}],
        "bufferViews": views, "buffers": [{"byteLength": len(binary)}]}
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * ((-len(text)) % 4)
    total = 12 + 8 + len(text) + 8 + len(binary)
    path.write_bytes(struct.pack("<4sII", b"glTF", 2, total) + struct.pack("<I4s", len(text), b"JSON")
                     + text + struct.pack("<I4s", len(binary), b"BIN\0") + binary)


if __name__ == "__main__":
    (params.ROOT / "web").mkdir(exist_ok=True)
    for version in map(int, sys.argv[1:]):
        values = params.load(version)
        shape = wheel.build(values).Solids()[0]
        positions, normals, triangles = tessellate(shape)
        path = params.ROOT / "web" / f"wheel-{version}.glb"
        write(path, positions, normals, triangles, values["part_name"])
        print(version, "tris", len(triangles), "verts", len(positions), "bytes", path.stat().st_size)
