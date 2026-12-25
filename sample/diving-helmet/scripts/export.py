import struct
import sys
from pathlib import Path

import bpy
import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import bake
import build
import materials

WEB_QUALITY = 0.34


def glb(path, textured):
    path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=str(path), export_format="GLB", export_yup=True, export_apply=True,
        export_animations=False, export_cameras=False, export_lights=False,
        export_extras=False, export_texcoords=textured, export_tangents=False,
        export_image_format="JPEG", export_jpeg_quality=82, export_image_quality=82,
    )
    print(f"GLB {path.name} bytes={path.stat().st_size}")


def stl(path):
    chunks = []
    for ob in build.meshes():
        mesh = ob.data
        mesh.calc_loop_triangles()
        co = np.array([ob.matrix_world @ v.co for v in mesh.vertices], np.float64) * 1000
        idx = np.array([t.vertices for t in mesh.loop_triangles])
        tri = co[idx].astype(np.float32)
        n = np.cross(tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 0])
        n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-20)
        rec = np.zeros(len(tri), dtype=[("n", "<f4", 3), ("v", "<f4", (3, 3)), ("a", "<u2")])
        rec["n"], rec["v"] = n, tri
        chunks.append(rec)
    data = np.concatenate(chunks)
    header = b"binary stl diving helmet millimetres".ljust(80, b" ")
    path.write_bytes(header + struct.pack("<I", len(data)) + data.tobytes())
    print(f"STL {path.parent.name} tris={len(data)} bytes={path.stat().st_size}")


def full(version):
    build.make(version)
    folder = build.folder(version)
    stl(folder / "helmet.stl")
    if version == 5:
        bake.run(2048, 10)
    glb(folder / "helmet.glb", version == 5)


def join_by_material():
    groups = {}
    for ob in build.meshes():
        groups.setdefault(ob.data.materials[0].name, []).append(ob)
    for name, objects in sorted(groups.items()):
        bake.select(objects)
        if len(objects) > 1:
            bpy.ops.object.join()
        joined = bpy.context.view_layer.objects.active
        joined.name = joined.data.name = f"helmet_{name}"
    for coll in list(bpy.data.collections):
        if not coll.objects:
            bpy.data.collections.remove(coll)


def web(version):
    build.make(version, WEB_QUALITY)
    if version == 5:
        bake.run(1024, 16)
        glass = materials.principled(bpy.data.materials["dark_port_glass"])
        glass.inputs["Coat Weight"].default_value = 0.0
        glass.inputs["Specular IOR Level"].default_value = 0.5
    join_by_material()
    tris = sum(len(p.vertices) - 2 for o in build.meshes() for p in o.data.polygons)
    print(f"WEB v{version} tris={tris} objects={len(build.meshes())}")
    glb(build.ROOT / "web" / f"helmet-{version}.glb", version == 5)


kind, versions = sys.argv[1], [int(a) for a in sys.argv[2:]]
for v in versions:
    {"full": full, "web": web}[kind](v)
