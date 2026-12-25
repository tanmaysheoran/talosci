import bpy


def base(name):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    return mat


def principled(mat):
    return mat.node_tree.nodes["Principled BSDF"]


def color(r, g, b):
    return (r, g, b, 1)


def flat(name, value, rough, metal=0.0):
    mat = base(name)
    p = principled(mat)
    p.inputs["Base Color"].default_value = color(value, value, value * 1.03)
    p.inputs["Roughness"].default_value = rough
    p.inputs["Metallic"].default_value = metal
    mat.diffuse_color = color(value, value, value)
    return mat


class Tree:
    def __init__(self, mat):
        self.t = mat.node_tree

    def node(self, kind, **props):
        n = self.t.nodes.new(kind)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def feed(self, socket, value):
        if isinstance(value, bpy.types.NodeSocket):
            self.t.links.new(value, socket)
        else:
            socket.default_value = value

    def math(self, op, a, b=0.0, clamp=True):
        n = self.node("ShaderNodeMath", operation=op, use_clamp=clamp)
        self.feed(n.inputs[0], a)
        self.feed(n.inputs[1], b)
        return n.outputs[0]

    def mul(self, a, b):
        return self.math("MULTIPLY", a, b, False)

    def add(self, a, b):
        return self.math("ADD", a, b, False)

    def centred(self, a, amount):
        return self.mul(self.math("SUBTRACT", a, 0.5, False), amount)

    def ramp(self, value, lo, hi):
        n = self.node("ShaderNodeMapRange", interpolation_type="SMOOTHSTEP")
        self.feed(n.inputs["Value"], value)
        n.inputs["From Min"].default_value = lo
        n.inputs["From Max"].default_value = hi
        return n.outputs["Result"]

    def mix(self, factor, a, b):
        n = self.node("ShaderNodeMix", data_type="RGBA")
        self.feed(n.inputs[0], factor)
        self.feed(n.inputs[6], a)
        self.feed(n.inputs[7], b)
        return n.outputs[2]

    def lerp(self, factor, a, b):
        return self.add(a, self.mul(self.math("SUBTRACT", b, a, False), factor))

    def noise(self, scale, detail=4.0, rough=0.6, offset=(0, 0, 0), stretch=(1, 1, 1)):
        geom = self.node("ShaderNodeNewGeometry")
        m = self.node("ShaderNodeMapping")
        self.feed(m.inputs["Vector"], geom.outputs["Position"])
        m.inputs["Location"].default_value = offset
        m.inputs["Scale"].default_value = stretch
        n = self.node("ShaderNodeTexNoise")
        self.feed(n.inputs["Vector"], m.outputs["Vector"])
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        return n.outputs["Fac"]

    def cavity(self, distance):
        n = self.node("ShaderNodeAmbientOcclusion", samples=3)
        n.inputs["Distance"].default_value = distance
        return self.math("SUBTRACT", 1.0, n.outputs["AO"])

    def edge(self, radius):
        b = self.node("ShaderNodeBevel", samples=3)
        b.inputs["Radius"].default_value = radius
        g = self.node("ShaderNodeNewGeometry")
        d = self.node("ShaderNodeVectorMath", operation="DOT_PRODUCT")
        self.feed(d.inputs[0], b.outputs["Normal"])
        self.feed(d.inputs[1], g.outputs["Normal"])
        return self.ramp(self.math("SUBTRACT", 1.0, d.outputs["Value"]), 0.008, 0.09)


def metal(name, c):
    mat = base(name)
    t = Tree(mat)
    big = t.noise(13, 5, 0.62)
    mid = t.noise(46, 6, 0.68, (3.1, 1.7, 5.2))
    fine = t.noise(380, 3, 0.6, (7.7, 2.2, 0.4))
    streak = t.noise(34, 4, 0.6, (1.3, 8.1, 2.4), (1.6, 1.6, 0.22))
    cav = t.cavity(c["reach"])
    edge = t.edge(0.0022)
    col = t.mix(t.ramp(big, 0.42, 0.66), color(*c["mid"]), color(*c["dark"]))
    col = t.mix(t.ramp(mid, 0.50, 0.70), col, color(*c["light"]))
    col = t.mix(t.mul(t.ramp(streak, 0.52, 0.72), 0.65), col, color(*c["brown"]))
    col = t.mix(t.mul(t.ramp(fine, 0.56, 0.72), 0.3), col, color(*c["brown"]))
    tarnish = t.noise(24, 9, 0.75, (4.2, 6.6, 8.8))
    col = t.mix(t.mul(t.ramp(tarnish, 0.52, 0.60), 0.6), col, color(*c["brown"]))
    rough = t.lerp(t.ramp(big, 0.38, 0.68), c["rough"], c["rough"] + 0.17)
    rough = t.add(rough, t.centred(fine, 0.22))
    rough = t.add(rough, t.mul(t.ramp(tarnish, 0.52, 0.60), 0.10))
    grime = t.ramp(t.add(cav, t.centred(mid, 0.5)), 0.16, 0.52)
    col = t.mix(grime, col, color(0.028, 0.017, 0.010))
    rough = t.lerp(grime, rough, 0.55)
    wear = t.math("MULTIPLY", edge, t.ramp(mid, 0.33, 0.55))
    wear = t.math("MULTIPLY", wear, t.math("SUBTRACT", 1.0, grime))
    col = t.mix(wear, col, color(*c["polish"]))
    rough = t.lerp(wear, rough, 0.18)
    patch = t.noise(30, 8, 0.72, (9.4, 4.4, 1.1), (1, 1, 0.6))
    verd = t.math("MULTIPLY", t.ramp(cav, 0.10, 0.34), t.ramp(patch, 0.485, 0.56))
    drip = t.math("MULTIPLY", t.ramp(streak, 0.60, 0.74), t.ramp(patch, 0.56, 0.66))
    drip = t.math("MULTIPLY", drip, t.ramp(cav, 0.02, 0.12))
    verd = t.math("MAXIMUM", verd, t.math("MULTIPLY", drip, 0.75))
    green = t.mix(t.ramp(fine, 0.4, 0.62), color(0.045, 0.165, 0.125), color(0.14, 0.34, 0.27))
    col = t.mix(verd, col, green)
    rough = t.lerp(verd, rough, 0.78)
    metallic = t.math("SUBTRACT", 1.0, t.math("MULTIPLY", verd, 0.9))
    p = principled(mat)
    t.feed(p.inputs["Base Color"], col)
    t.feed(p.inputs["Roughness"], rough)
    t.feed(p.inputs["Metallic"], metallic)
    bump = t.node("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.22
    bump.inputs["Distance"].default_value = 0.0012
    dents = t.add(t.noise(28, 2, 0.5, (2, 9, 4)), t.mul(fine, 0.12))
    t.feed(bump.inputs["Height"], t.add(dents, t.mul(verd, 0.25)))
    t.feed(p.inputs["Normal"], bump.outputs["Normal"])
    mat.diffuse_color = color(*c["mid"])
    return mat


COPPER = dict(mid=(0.43, 0.155, 0.078), dark=(0.17, 0.062, 0.036), light=(0.62, 0.25, 0.13),
              brown=(0.085, 0.038, 0.024), polish=(0.90, 0.46, 0.28), rough=0.27, reach=0.016)
BRASS = dict(mid=(0.27, 0.170, 0.060), dark=(0.115, 0.072, 0.028), light=(0.44, 0.30, 0.105),
             brown=(0.065, 0.040, 0.018), polish=(0.88, 0.64, 0.27), rough=0.27, reach=0.010)


def glass(name, dark):
    mat = base(name)
    p = principled(mat)
    p.inputs["Base Color"].default_value = color(*dark)
    p.inputs["Roughness"].default_value = 0.025
    p.inputs["IOR"].default_value = 1.52
    p.inputs["Specular IOR Level"].default_value = 1.0
    p.inputs["Coat Weight"].default_value = 0.6
    p.inputs["Coat Roughness"].default_value = 0.015
    p.inputs["Coat IOR"].default_value = 1.6
    mat.diffuse_color = color(*dark)
    return mat


def assign(version):
    if version == 1:
        clay = flat("clay_light", 0.23, 0.55)
        table = dict.fromkeys(("copper", "brass", "glass", "rubber"), clay)
    elif version < 5:
        table = {
            "copper": flat("clay_mid", 0.165, 0.40),
            "brass": flat("clay_light", 0.27, 0.38),
            "glass": flat("clay_glass", 0.03, 0.07),
            "rubber": flat("clay_dark", 0.075, 0.6),
        }
    else:
        rubber = base("rubber_gasket")
        p = principled(rubber)
        p.inputs["Base Color"].default_value = color(0.014, 0.012, 0.010)
        p.inputs["Roughness"].default_value = 0.55
        table = {
            "copper": metal("aged_copper", COPPER),
            "brass": metal("worn_brass", BRASS),
            "glass": glass("dark_port_glass", (0.006, 0.016, 0.017)),
            "rubber": rubber,
        }
    for ob in bpy.context.scene.objects:
        if ob.type == "MESH":
            ob.data.materials.clear()
            ob.data.materials.append(table[ob["role"]])
