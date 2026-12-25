import argparse
import json
import sys
from pathlib import Path

import bpy
import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import studio
from strip_png import strip
from build import NAMES, ROOT

def soften(path):
    img = bpy.data.images.load(path)
    w, h = img.size
    px = np.empty(w * h * 4, np.float32)
    img.pixels.foreach_get(px)
    px = px.reshape(h, w, 4)
    y, x = np.mgrid[0:h, 0:w]
    d = np.hypot((x / w - 0.5) / 0.49, (y / h - 0.13) / 0.24)
    fade = np.clip((1.0 - d) / 0.55, 0, 1)
    fade = np.minimum(fade, np.clip((y / h - 0.004) / 0.07, 0, 1))
    fade = fade * fade * (3 - 2 * fade)
    shadow = (px[:, :, :3].max(axis=2) < 0.03) & (px[:, :, 3] < 0.95)
    alpha = np.clip((px[:, :, 3] - 0.02) / 0.98, 0, 1) * fade
    px[:, :, 3] = np.where(shadow, alpha, px[:, :, 3])
    img.pixels.foreach_set(px.ravel())
    img.filepath_raw = path
    img.file_format = "PNG"
    img.save()


a = argparse.ArgumentParser()
a.add_argument("version", type=int)
a.add_argument("--out")
a.add_argument("--size", type=int, default=1200)
a.add_argument("--samples", type=int, default=192)
a.add_argument("--azimuth", type=float)
a.add_argument("--glb")
a.add_argument("--crop", type=float, nargs=4)
args = a.parse_args()

if args.glb:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(ROOT / args.glb))
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    pts = [o.matrix_world @ v.co for o in meshes for v in o.data.vertices]
    size = [round(max(p[i] for p in pts) - min(p[i] for p in pts), 4) for i in range(3)]
    tris = sum(len(p.vertices) - 2 for o in meshes for p in o.data.polygons)
    print("REIMPORT", args.glb, "objects", len(meshes), "size", size, "tris", tris)
else:
    bpy.ops.wm.open_mainfile(filepath=str(ROOT / "versions" / NAMES[args.version] / "helmet.blend"))
if args.azimuth is not None:
    studio.AZIMUTH = studio.math.radians(args.azimuth)
position, target, vfov = studio.setup(args.size, args.size * 3 // 4, args.samples)
if args.azimuth is None and not args.glb:
    up = lambda v: [round(v.x, 5), round(v.z, 5), round(-v.y, 5)]
    (ROOT / "renders" / "camera.json").write_text(json.dumps(
        {"position": up(position), "target": up(target), "fov_vertical_deg": round(vfov, 4),
         "aspect": round(4 / 3, 6), "units": "metres", "up_axis": "Y"}, indent=2) + "\n")
r = bpy.context.scene.render
if args.crop:
    r.use_border = r.use_crop_to_border = True
    r.border_min_x, r.border_max_x, r.border_min_y, r.border_max_y = args.crop
r.filepath = str(ROOT / args.out if args.out else ROOT / "renders" / f"helmet-{args.version}.png")
bpy.ops.render.render(write_still=True)
if not args.crop:
    soften(r.filepath)
strip(r.filepath)
