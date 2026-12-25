import argparse
import json
import math
import sys
from pathlib import Path
import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parent.parent
FLOOR_Z = -5.05
ALUMINIUM = (0.40, 0.42, 0.45, 1.0)
ROUGHNESS = 0.31
SHARP_DEG = 32.0


def arguments():
    parser = argparse.ArgumentParser()
    parser.add_argument("mesh")
    parser.add_argument("output")
    parser.add_argument("--camera", default="main")
    parser.add_argument("--width", type=int, default=480)
    parser.add_argument("--samples", type=int, default=24)
    parser.add_argument("--back", action="store_true")
    return parser.parse_args(sys.argv[1:])


def from_gltf(v):
    return Vector((v[0], -v[2], v[1]))


def camera(name, width, back):
    data = json.loads((ROOT / "renders" / "camera.json").read_text())[name]
    scene = bpy.context.scene
    scene.render.resolution_x = width
    scene.render.resolution_y = round(width / data["aspect"])
    cam = bpy.data.cameras.new("camera")
    cam.sensor_fit = "VERTICAL"
    cam.angle_y = math.radians(data["vertical_fov_deg"])
    cam.clip_end = 5000
    obj = bpy.data.objects.new("camera", cam)
    scene.collection.objects.link(obj)
    position, target = from_gltf(data["position"]), from_gltf(data["target"])
    if back:
        offset = position - target
        position = target + Vector((offset.x, offset.y, -offset.z * 1.3))
    obj.location = position
    obj.rotation_euler = (target - position).to_track_quat("-Z", "Y").to_euler()
    scene.camera = obj


def load(path):
    if path.endswith(".glb"):
        bpy.ops.import_scene.gltf(filepath=path)
        return next(o for o in bpy.context.selected_objects if o.type == "MESH")
    else:
        bpy.ops.wm.stl_import(filepath=path)
        obj = bpy.context.selected_objects[0]
    obj.data.shade_smooth()
    obj.data.set_sharp_from_angle(angle=math.radians(SHARP_DEG))
    return obj


def material(name):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    return mat, mat.node_tree.nodes, mat.node_tree.links


def aluminium():
    mat, nodes, links = material("satin aluminium")
    bsdf = nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = ALUMINIUM
    bsdf.inputs["Metallic"].default_value = 1.0
    bsdf.inputs["Roughness"].default_value = ROUGHNESS
    return mat


def world():
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("studio")
    scene.world.use_nodes = True
    nodes, links = scene.world.node_tree.nodes, scene.world.node_tree.links
    coords = nodes.new("ShaderNodeTexCoord")
    split = nodes.new("ShaderNodeSeparateXYZ")
    links.new(coords.outputs["Generated"], split.inputs[0])
    shift = nodes.new("ShaderNodeMapRange")
    shift.inputs["From Min"].default_value = -1
    links.new(split.outputs["Z"], shift.inputs["Value"])
    ramp = nodes.new("ShaderNodeValToRGB")
    links.new(shift.outputs["Result"], ramp.inputs["Fac"])
    stops = [(0.0, 0.22), (0.42, 0.09), (0.52, 0.75), (0.62, 0.22), (0.80, 0.55), (1.0, 0.95)]
    elements = ramp.color_ramp.elements
    while len(elements) < len(stops):
        elements.new(0.5)
    for element, (position, value) in zip(elements, stops):
        element.position = position
        element.color = (value * 0.97, value * 0.99, value * 1.03, 1)
    links.new(ramp.outputs["Color"], nodes["Background"].inputs["Color"])


def area(position, energy, size, target=(0, 0, 10)):
    light = bpy.data.lights.new("area", "AREA")
    light.energy = energy
    light.size = size
    obj = bpy.data.objects.new("area", light)
    obj.location = position
    obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.collection.objects.link(obj)


def stage(back, floor):
    area((-90, -70, 130), 230000, 55)
    area((120, 20, 45), 110000, 25)
    area((10, 130, 70), 160000, 40)
    if back:
        area((-40, -60, -120), 150000, 60)
        return
    if not floor:
        return
    bpy.ops.mesh.primitive_plane_add(size=1500, location=(0, 0, FLOOR_Z))
    bpy.context.object.is_shadow_catcher = True


def settings(samples):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = samples
    scene.cycles.adaptive_threshold = 0.03
    scene.cycles.use_denoising = True
    scene.cycles.denoiser = "OPENIMAGEDENOISE"
    scene.cycles.sample_clamp_indirect = 6.0
    scene.render.threads_mode = "FIXED"
    scene.render.threads = 4
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.view_settings.view_transform = "Standard"


def main():
    args = arguments()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    obj = load(args.mesh)
    if args.mesh.endswith(".glb"):
        print("glb", len(obj.data.polygons), "polygons", [round(v, 2) for v in obj.dimensions],
              [m.name for m in obj.data.materials], "custom normals", obj.data.has_custom_normals)
    else:
        obj.data.materials.clear()
        obj.data.materials.append(aluminium())
    settings(args.samples)
    camera(args.camera, args.width, args.back)
    world()
    stage(args.back, args.camera == "main")
    bpy.context.scene.render.filepath = str(Path(args.output).resolve())
    bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    main()
