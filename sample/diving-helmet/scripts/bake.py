import bpy

import materials


def select(objects):
    bpy.ops.object.select_all(action="DESELECT")
    for ob in objects:
        ob.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]


def unwrap(objects):
    select(objects)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=1.15, island_margin=0.0, rotate_method="AXIS_ALIGNED")
    bpy.ops.uv.average_islands_scale()
    bpy.ops.uv.pack_islands(margin_method="FRACTION", margin=0.0015, rotate=True,
                            shape_method="AABB")
    bpy.ops.object.mode_set(mode="OBJECT")


def emit_pass(mats, channel):
    for mat in mats:
        t = materials.Tree(mat)
        p = materials.principled(mat)
        out = mat.node_tree.nodes["Material Output"]
        e = t.node("ShaderNodeEmission")

        def source(name):
            s = p.inputs[name]
            return s.links[0].from_socket if s.links else s.default_value

        if channel == "color":
            t.feed(e.inputs["Color"], source("Base Color"))
        else:
            c = t.node("ShaderNodeCombineColor")
            c.inputs[0].default_value = 1.0
            t.feed(c.inputs[1], source("Roughness"))
            t.feed(c.inputs[2], source("Metallic"))
            t.feed(e.inputs["Color"], c.outputs["Color"])
        t.feed(out.inputs["Surface"], e.outputs["Emission"])


def bake_image(target, mats, name, size, space):
    img = bpy.data.images.new(name, size, size, alpha=False)
    img.colorspace_settings.name = space
    for mat in mats:
        node = mat.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = img
        mat.node_tree.nodes.active = node
    bpy.ops.object.bake(type="EMIT", margin=6, use_clear=True)
    img.pack()
    return img


def baked_material(color, orm):
    mat = materials.base("weathered_metal")
    t = materials.Tree(mat)
    p = materials.principled(mat)
    base = t.node("ShaderNodeTexImage", image=color)
    packed = t.node("ShaderNodeTexImage", image=orm)
    split = t.node("ShaderNodeSeparateColor")
    t.feed(split.inputs["Color"], packed.outputs["Color"])
    t.feed(p.inputs["Base Color"], base.outputs["Color"])
    t.feed(p.inputs["Roughness"], split.outputs["Green"])
    t.feed(p.inputs["Metallic"], split.outputs["Blue"])
    return mat


def run(size, samples):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.render.threads_mode, scene.render.threads = "FIXED", 4
    scene.cycles.samples = samples
    scene.cycles.seed = 7
    scene.cycles.use_denoising = False
    solid = [o for o in scene.objects if o.type == "MESH" and o["role"] != "glass"]
    solid.sort(key=lambda o: o.name)
    unwrap(solid)
    copies = []
    for ob in solid:
        dup = ob.copy()
        dup.data = ob.data.copy()
        scene.collection.objects.link(dup)
        copies.append(dup)
        ob.hide_render = True
    select(copies)
    bpy.ops.object.join()
    target = bpy.context.view_layer.objects.active
    mats = [m for m in target.data.materials]
    emit_pass(mats, "color")
    color = bake_image(target, mats, "helmet_basecolor", size, "sRGB")
    emit_pass(mats, "orm")
    orm = bake_image(target, mats, "helmet_metal_rough", size, "Non-Color")
    if size <= 1024:
        orm.scale(size // 2, size // 2)
        orm.pack()
    bpy.data.objects.remove(target)
    final = baked_material(color, orm)
    for ob in solid:
        ob.hide_render = False
        ob.data.materials.clear()
        ob.data.materials.append(final)
