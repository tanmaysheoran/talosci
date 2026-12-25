import io
import math
import os
import sys

MAX_INPUT = 32 << 20
MAX_TRIANGLES = 200_000
MAX_VERTICES = 600_000
MAX_FACES = 100_000


def _apply_limits() -> None:
    import resource

    for limit, cap in (
        (resource.RLIMIT_CPU, 10),
        (resource.RLIMIT_AS, 1024 << 20),
        (resource.RLIMIT_CORE, 0),
    ):
        soft, _ = resource.getrlimit(limit)
        cap = min(cap, soft) if soft != resource.RLIM_INFINITY else cap
        resource.setrlimit(limit, (cap, cap))


def _tessellate(member: bytes) -> list:
    from OCP.Bnd import Bnd_Box
    from OCP.BRep import BRep_Builder, BRep_Tool
    from OCP.BRepBndLib import BRepBndLib
    from OCP.BRepMesh import BRepMesh_IncrementalMesh
    from OCP.BRepTools import BRepTools
    from OCP.TopAbs import TopAbs_FACE, TopAbs_REVERSED
    from OCP.TopExp import TopExp_Explorer
    from OCP.TopLoc import TopLoc_Location
    from OCP.TopoDS import TopoDS, TopoDS_Shape

    shape = TopoDS_Shape()
    BRepTools.Read_s(shape, io.BytesIO(member), BRep_Builder())
    if shape.IsNull():
        raise ValueError("OpenCascade could not read the BRep.")

    box = Bnd_Box()
    BRepBndLib.Add_s(shape, box, False)
    extent = box.SquareExtent()
    if box.IsVoid() or box.IsOpen() or not math.isfinite(extent):
        raise ValueError("BRep requires finite bounds.")
    deflection = min(0.25, max(0.0001, math.sqrt(extent) * 0.001))
    mesher = BRepMesh_IncrementalMesh(shape, deflection, False, 0.25, False)
    if not mesher.IsDone():
        raise ValueError("OpenCascade did not complete tessellation.")

    faces = []
    total_nodes = total_triangles = 0
    explorer = TopExp_Explorer(shape, TopAbs_FACE)
    while explorer.More():
        if len(faces) >= MAX_FACES:
            raise ValueError("BRep exceeds the face limit.")
        face = TopoDS.Face(explorer.Current())
        location = TopLoc_Location()
        mesh = BRep_Tool.Triangulation_s(face, location)
        if mesh is None:
            raise ValueError("OpenCascade did not triangulate a BRep face.")
        nodes, triangles = mesh.NbNodes(), mesh.NbTriangles()
        total_nodes += nodes
        total_triangles += triangles
        if total_nodes > MAX_VERTICES or total_triangles > MAX_TRIANGLES:
            raise ValueError("BRep exceeds scene geometry bounds.")

        transform = location.Transformation()
        reverse = (face.Orientation() == TopAbs_REVERSED) != transform.IsNegative()
        vertices = [mesh.Node(i).Transformed(transform).Coord() for i in range(1, nodes + 1)]
        indices = []
        for i in range(1, triangles + 1):
            a, b, c = mesh.Triangle(i).Get()
            indices.append((a - 1, c - 1, b - 1) if reverse else (a - 1, b - 1, c - 1))
        faces.append((vertices, indices))
        explorer.Next()
    return faces


def _main() -> int:
    try:
        _apply_limits()
    except (ImportError, AttributeError, OSError, ValueError):
        return 3
    with os.fdopen(os.dup(sys.stdout.fileno()), "wb") as output:
        with open(os.devnull, "wb") as sink:
            os.dup2(sink.fileno(), sys.stdout.fileno())
        try:
            import OCP  # noqa: F401
        except (ImportError, OSError):
            return 2
        from talos_ci import _native

        data = sys.stdin.buffer.read(MAX_INPUT + 1)
        if len(data) > MAX_INPUT:
            return 1
        result = _native._design_scene("fcstd", data, tessellate=_tessellate)
        output.write(result.encode("utf-8"))
    return 0


if __name__ == "__main__":
    raise SystemExit(_main())
