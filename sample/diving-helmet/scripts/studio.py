import json
import math
from pathlib import Path

import bpy
from bpy_extras.object_utils import world_to_camera_view
from mathutils import Vector

HERE = Path(__file__).resolve().parent
AZIMUTH = math.radians(33)
ELEVATION = math.radians(7)
LENS = 70.0
FILL = 0.82


def area(name, pos, power, size, tint=(1, 1, 1), size_y=None, target=(0, 0, 0.25)):
    light = bpy.data.lights.new(name, "AREA")
    light.energy = power
    light.color = tint
    light.shape = "RECTANGLE"
    light.size = size
    light.size_y = size_y or size
    ob = bpy.data.objects.new(name, light)
    bpy.context.scene.collection.objects.link(ob)
    ob.location = pos
    ob.rotation_euler = (Vector(target) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()


def around(az, el, dist):
    a, e = math.radians(az), math.radians(el)
    return (dist * math.sin(a) * math.cos(e), -dist * math.cos(a) * math.cos(e),
            0.25 + dist * math.sin(e))


def lights():
    area("key", around(-28, 42, 1.3), 15.0, 0.55, (1.0, 0.93, 0.84))
    area("fill", around(78, 12, 1.4), 4.0, 1.1, (0.82, 0.88, 1.0))
    area("rim_right", around(132, 30, 1.0), 14.0, 0.18, (0.86, 0.92, 1.0), 0.9)
    area("rim_left", around(-122, 22, 1.0), 9.0, 0.22, (1.0, 0.88, 0.74), 0.8)
    area("top", (0.05, -0.05, 1.45), 7.0, 0.8)
    area("strip", around(62, 24, 1.1), 2.2, 0.08, (1, 1, 1), 0.7)
    area("softbox", around(-42, 20, 1.2), 4.5, 0.26, (0.93, 0.96, 1.0), 0.6)


def world():
    w = bpy.data.worlds.new("studio")
    bpy.context.scene.world = w
    w.use_nodes = True
    t = w.node_tree
    bg = t.nodes["Background"]
    coord = t.nodes.new("ShaderNodeTexCoord")
    sep = t.nodes.new("ShaderNodeSeparateXYZ")
    ramp = t.nodes.new("ShaderNodeValToRGB")
    mr = t.nodes.new("ShaderNodeMapRange")
    mr.inputs["From Min"].default_value = -1
    t.links.new(coord.outputs["Generated"], sep.inputs[0])
    t.links.new(sep.outputs["Z"], mr.inputs["Value"])
    t.links.new(mr.outputs["Result"], ramp.inputs["Fac"])
    e = ramp.color_ramp.elements
    e[0].position, e[0].color = 0.0, (0.22, 0.20, 0.19, 1)
    e[1].position, e[1].color = 1.0, (0.55, 0.60, 0.68, 1)
    for pos, col in ((0.44, (0.10, 0.09, 0.085, 1)), (0.53, (0.75, 0.76, 0.78, 1)),
                     (0.68, (0.22, 0.24, 0.27, 1))):
        e.new(pos).color = col
    t.links.new(ramp.outputs["Color"], bg.inputs["Color"])
    bg.inputs["Strength"].default_value = 0.75


def camera():
    pts = [Vector(p) for p in json.loads((HERE.parent / "renders" / "camera_points.json").read_text())]
    cam = bpy.data.cameras.new("cam")
    cam.lens = LENS
    cam.sensor_width = 36
    ob = bpy.data.objects.new("cam", cam)
    scene = bpy.context.scene
    scene.collection.objects.link(ob)
    scene.camera = ob
    out = Vector((math.sin(AZIMUTH) * math.cos(ELEVATION),
                  -math.cos(AZIMUTH) * math.cos(ELEVATION), math.sin(ELEVATION)))
    turn = out.to_track_quat("Z", "Y")
    ob.rotation_euler = turn.to_euler()
    right, up = turn @ Vector((1, 0, 0)), turn @ Vector((0, 1, 0))
    target, dist = Vector((0, 0, 0.23)), 1.3
    width = cam.sensor_width / cam.lens
    height = width * scene.render.resolution_y / scene.render.resolution_x
    for _ in range(16):
        ob.location = target + out * dist
        bpy.context.view_layer.update()
        uv = [world_to_camera_view(scene, ob, p) for p in pts[::3]]
        xs, ys = [p.x for p in uv], [p.y for p in uv]
        target += right * ((min(xs) + max(xs)) / 2 - 0.5) * width * dist
        target += up * ((min(ys) + max(ys)) / 2 - 0.515) * height * dist
        dist *= (max(ys) - min(ys)) / FILL
    ob.location = target + out * dist
    return ob.location.copy(), target, math.degrees(2 * math.atan(height / 2))


def floor():
    bpy.ops.mesh.primitive_plane_add(size=6, location=(0, 0, -0.0062))
    bpy.context.object.is_shadow_catcher = True


def setup(width, height, samples):
    scene = bpy.context.scene
    r = scene.render
    r.engine = "CYCLES"
    r.resolution_x, r.resolution_y = width, height
    r.film_transparent = True
    r.threads_mode, r.threads = "FIXED", 4
    r.image_settings.file_format = "PNG"
    r.image_settings.color_mode = "RGBA"
    c = scene.cycles
    c.samples = samples
    c.seed = 7
    c.use_denoising = True
    c.denoiser = "OPENIMAGEDENOISE"
    c.adaptive_threshold = 0.02
    c.sample_clamp_indirect = 6.0
    c.max_bounces = 8
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.look = "AgX - Medium High Contrast"
    lights()
    world()
    view = camera()
    floor()
    return view
