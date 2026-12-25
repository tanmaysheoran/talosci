import json
import sys
from pathlib import Path

import bpy

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import body
import dents
import fittings
import geo
import materials
import ports

ROOT = HERE.parent
NAMES = {1: "1-blockout", 2: "2-windows", 3: "3-hardware", 4: "4-dents",
         5: "5-weathered"}


def folder(version):
    path = ROOT / "versions" / NAMES[version]
    path.mkdir(parents=True, exist_ok=True)
    return path


def scrub(path):
    data = path.read_bytes()
    for text in (str(ROOT), str(Path.home())):
        raw = text.encode()
        data = data.replace(raw, b"/" * len(raw))
    path.write_bytes(data)


def make(version, quality=1.0):
    geo.Q = quality
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.name = "diving_helmet"
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0
    scene.render.filepath = "//"
    body.corselet(version)
    body.neck(version)
    body.bonnet(version)
    if version == 1:
        ports.simple()
    else:
        ports.detailed(version)
    if version > 2:
        fittings.all_fittings()
    if version > 3:
        dents.apply()
    materials.assign(version)
    if geo.web():
        weight_normals()


def weight_normals():
    for ob in meshes():
        bpy.context.view_layer.objects.active = ob
        mod = ob.modifiers.new("weighted", "WEIGHTED_NORMAL")
        mod.keep_sharp = True
        bpy.ops.object.modifier_apply(modifier=mod.name)


def meshes():
    return sorted(
        (o for o in bpy.context.scene.objects if o.type == "MESH"), key=lambda o: o.name
    )


def build(version):
    make(version)
    path = folder(version) / "helmet.blend"
    bpy.context.preferences.filepaths.save_version = 0
    bpy.ops.wm.save_as_mainfile(filepath=str(path), compress=False, relative_remap=False)
    scrub(path)
    tris = sum(len(p.vertices) - 2 for o in meshes() for p in o.data.polygons)
    pts = [o.matrix_world @ v.co for o in meshes() for v in o.data.vertices]
    size = [round(max(p[i] for p in pts) - min(p[i] for p in pts), 4) for i in range(3)]
    print(f"BUILT v{version} objects={len(meshes())} tris={tris} size={size}")
    if version == 3:
        (ROOT / "renders").mkdir(exist_ok=True)
        (ROOT / "renders" / "camera_points.json").write_text(
            json.dumps([[round(c, 5) for c in p] for p in pts])
        )


if __name__ == "__main__":
    for v in [int(a) for a in sys.argv[1:]] or [3, 1, 2, 4, 5]:
        build(v)
