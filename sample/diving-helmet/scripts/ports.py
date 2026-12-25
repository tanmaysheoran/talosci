import math

from mathutils import Matrix, Vector

import body
import geo
import hardware as hw


def specs():
    front = Vector((0, -0.141, 0.285))
    out = [("front", front, Vector((0, -1, 0)), 0.056, 0.080)]
    for name, side in (("right", 1), ("left", -1)):
        p, _ = body.surface(side * math.radians(80), 0.296)
        a = math.radians(80)
        axis = Vector((side * math.sin(a), -math.cos(a), 0.03)).normalized()
        out.append((name, p + axis * 0.001, axis, 0.034, 0.053))
    a = math.radians(48)
    axis = Vector((0, -math.cos(a), math.sin(a)))
    p, _ = body.surface(0, 0.397)
    out.append(("top", p, axis, 0.022, 0.036))
    return out


def simple():
    for name, origin, axis, rg, ro in specs():
        m = geo.frame(origin, axis)
        ring = geo.fillet(
            [(rg, -0.04), (ro, -0.04), (ro, 0.022), (rg, 0.022)], 0.004, 2
        )
        mesh = geo.Mesh().add(*geo.lathe(ring, 56), matrix=m)
        geo.obj(f"port_{name}_ring", mesh, "viewports", "brass")
        cap = geo.disc_solid(rg + 0.002, -0.004, 0.012, 0.002, 56)
        geo.obj(f"port_{name}_glass", geo.Mesh().add(*cap, matrix=m),
                "viewports", "glass")


def detailed(level):
    for name, origin, axis, rg, ro in specs():
        m = geo.frame(origin, axis)
        boss(name, m, rg, ro)
        bezel(name, m, rg, ro)
        glass(name, m, rg)
    front_grille(level)
    for spec in specs()[1:3]:
        side_grille(level, *spec)
    front_hinge()
    if level > 2:
        for name, origin, axis, rg, ro in specs():
            screws(name, geo.frame(origin, axis), ro)
        front_latch()


def boss(name, m, rg, ro):
    pts = [(rg + 0.003, -0.042), (ro * 0.93, -0.042), (ro * 0.93, -0.006)]
    pts += [(ro * 1.06, -0.006), (ro * 1.06, 0.0045), (ro * 0.90, 0.006)]
    pts += [(ro * 0.86, 0.011), (rg + 0.003, 0.011)]
    if not geo.web():
        pts = geo.fillet(pts, 0.0022, 2)
    mesh = geo.Mesh().add(*geo.lathe(pts, 72 if name == "front" else 48), matrix=m)
    geo.obj(f"port_{name}_flange", mesh, "viewports", "brass")


def screws(name, m, ro):
    count = {"front": 18, "right": 12, "left": 12, "top": 8}[name]
    mesh = geo.Mesh()
    for i in range(count):
        a = math.tau * (i + 0.5) / count
        local = Matrix.Translation(
            (ro * 0.98 * math.cos(a), ro * 0.98 * math.sin(a), 0.0048)
        )
        hw.rivet(mesh, m @ local, min(0.0034, ro * 0.05))
    geo.obj(f"port_{name}_rivets", mesh, "hardware", "brass")


def bezel(name, m, rg, ro):
    r = ro * 0.865
    pts = [(rg, 0.008), (r - 0.003, 0.008), (r - 0.003, 0.0125)]
    for k in range(1 if geo.web() else 3):
        z = 0.0125 + k * 0.0026
        pts += [(r, z + 0.0005), (r, z + 0.0016), (r - 0.0024, z + 0.0024)]
    pts += [(r, 0.0208), (r, 0.0245), (r - 0.006, 0.0275)]
    pts += [(rg + 0.006, 0.0275), (rg + 0.0045, 0.0245), (rg + 0.0015, 0.0245)]
    pts += [(rg, 0.022)]
    seg = {"front": 72, "right": 56, "left": 56, "top": 40}[name]
    if not geo.web():
        pts = geo.fillet(pts, 0.0011, 1)
    mesh = geo.Mesh().add(*geo.lathe(pts, seg), matrix=m)
    geo.obj(f"port_{name}_threaded_frame", mesh, "viewports", "brass", 30)
    gasket = geo.torus(rg + 0.0005, 0.0021, 72, 8)
    mesh = geo.Mesh().add(*gasket, matrix=m @ Matrix.Translation((0, 0, 0.022)))
    geo.obj(f"port_{name}_gasket", mesh, "viewports", "rubber")
    if name == "front":
        lugs = geo.Mesh()
        for i in range(4):
            a = math.tau * i / 4 + math.pi / 4
            outline = [(-0.008, -0.006), (0.008, -0.006), (0.006, 0.0075), (-0.006, 0.0075)]
            local = Matrix.Rotation(a - math.pi / 2, 4, "Z")
            lift = Matrix.Translation((0, r + 0.0035, 0.019))
            lugs.add(*geo.prism(outline, 0.01, 0.002), matrix=m @ local @ lift)
        geo.obj("port_front_spanner_lugs", lugs, "viewports", "brass")


def glass(name, m, rg):
    top = 0.019
    crown = rg * 0.13
    rings = 3 if geo.web() else 8
    pts = [(0.0, 0.004), (rg + 0.002, 0.004), (rg + 0.002, top - 0.001)]
    for k in range(rings, -1, -1):
        r = rg * k / rings
        pts.append((r, top + crown * (1 - (r / rg) ** 2)))
    mesh = geo.Mesh().add(*geo.lathe(pts, 72, closed=False), matrix=m)
    geo.obj(f"port_{name}_glass", mesh, "viewports", "glass", 60)


def bar(mesh, m, axis, offset, half, z_end, bow, r):
    pts = []
    for k in range(17):
        t = -1 + 2 * k / 16
        z = z_end + bow * (1 - t * t) ** 0.6
        p = (offset, t * half, z) if axis == "y" else (t * half, offset, z)
        pts.append(m @ Vector(p))
    mesh.add(*geo.tube(pts, r, 10))


def grille(name, m, ring_r, z, minor, post_r, angle, fasten):
    mesh, bolts = geo.Mesh(), geo.Mesh()
    mesh.add(*geo.torus(ring_r, minor, 80, 10),
             matrix=m @ Matrix.Translation((0, 0, z)))
    for i in range(4):
        a = math.tau * i / 4 + angle
        x, y = ring_r * math.cos(a), ring_r * math.sin(a)
        post = geo.disc_solid(post_r, 0.020, z + 0.002, 0.001, 12)
        mesh.add(*post, matrix=m @ Matrix.Translation((x, y, 0)))
        fasten(bolts, m @ Matrix.Translation((x, y, z + 0.0025)), a)
    return mesh, bolts


def front_grille(level):
    _, origin, axis, rg, ro = specs()[0]
    m = geo.frame(origin, axis)
    ring_r, z = ro * 0.80, 0.031
    mesh, bolts = grille(
        "front", m, ring_r, z, 0.0038, 0.0046, 0.0,
        lambda b, t, a: hw.hex_bolt(b, t, 0.0038, a))
    for x in (-0.022, 0.022):
        bar(mesh, m, "y", x, math.sqrt(ring_r**2 - x * x), z, 0.013, 0.0026)
    for y in (-0.021, 0.021):
        bar(mesh, m, "x", y, math.sqrt(ring_r**2 - y * y), z, 0.0155, 0.0026)
    geo.obj("port_front_grille", mesh, "grilles", "brass")
    if level > 2:
        geo.obj("port_front_grille_bolts", bolts, "hardware", "brass")


def side_grille(level, name, origin, axis, rg, ro):
    m = geo.frame(origin, axis)
    ring_r, z = ro * 0.79, 0.030
    mesh, bolts = grille(
        name, m, ring_r, z, 0.0032, 0.0042, math.pi / 4,
        lambda b, t, a: hw.rivet(b, t, 0.0034))
    for x in (-0.0125, 0.0125):
        bar(mesh, m, "y", x, math.sqrt(ring_r**2 - x * x), z, 0.008, 0.0024)
    bar(mesh, m, "x", 0.0, ring_r, z, 0.0105, 0.0024)
    geo.obj(f"port_{name}_grille", mesh, "grilles", "brass")
    if level > 2:
        geo.obj(f"port_{name}_grille_bolts", bolts, "hardware", "brass")


def hinge_side():
    _, origin, axis, _, ro = specs()[0]
    m = geo.frame(origin, axis)
    x_axis = m.to_3x3() @ Vector((1, 0, 0))
    return m, ro, 1 if x_axis.x < 0 else -1


def front_hinge():
    m, ro, sign = hinge_side()
    mesh = geo.Mesh()
    hx = sign * (ro * 1.04)
    turn = Matrix.Rotation(math.pi / 2, 4, "X")
    for k, y in enumerate((-0.021, -0.007, 0.007, 0.021)):
        barrel = geo.disc_solid(0.0075, -0.0062, 0.0062, 0.0015, 16)
        mesh.add(*barrel, matrix=m @ Matrix.Translation((hx, y, 0.017)) @ turn)
        leaf = [(0, -0.0058), (sign * -0.02, -0.0058), (sign * -0.02, 0.0058), (0, 0.0058)]
        z = 0.0185 if k % 2 else 0.0085
        mesh.add(*geo.prism(leaf, 0.006, 0.0014), matrix=m @ Matrix.Translation((hx, y, z)))
    for y in (-0.030, 0.030):
        cap = geo.disc_solid(0.0052, -0.003, 0.003, 0.0022, 14)
        mesh.add(*cap, matrix=m @ Matrix.Translation((hx, y, 0.017)) @ turn)
    geo.obj("port_front_hinge", mesh, "viewports", "brass")


def front_latch():
    m, ro, sign = hinge_side()
    latch = geo.Mesh()
    lx = -sign * (ro * 1.03)
    tab = [(-0.014, -0.009), (0.008, -0.008), (0.011, 0.0), (0.008, 0.008), (-0.014, 0.009)]
    tab = [(-sign * x, y) for x, y in tab]
    latch.add(*geo.prism(tab, 0.008, 0.002),
              matrix=m @ Matrix.Translation((lx, 0, 0.016)))
    hw.wing_nut(latch, m @ Matrix.Translation((lx - sign * 0.001, 0, 0.022)), 0.9,
                math.pi / 2)
    geo.obj("port_front_latch", latch, "hardware", "brass")
