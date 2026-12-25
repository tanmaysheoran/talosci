import math

import bmesh
from mathutils import Vector

import bonnet_web
import geo
import hardware as hw

SY = 1.06
BONNET = [
    (0.180, 0.1120), (0.200, 0.1170), (0.230, 0.1265), (0.270, 0.1325),
    (0.310, 0.1315), (0.345, 0.1235), (0.375, 0.1080), (0.400, 0.0850),
    (0.416, 0.0580), (0.425, 0.0300), (0.428, 0.0),
]
NECK_Z = 0.166
CACHE = {}


def bonnet_profile(per=5):
    if per not in CACHE:
        pts = geo.spline([(r, z, 0) for z, r in BONNET], per)
        CACHE[per] = [(max(p.x, 0.0), p.y) for p in pts]
    return CACHE[per]


def radius_at(z):
    prof = bonnet_profile(12)
    for (r0, z0), (r1, z1) in zip(prof, prof[1:]):
        if z0 <= z <= z1:
            return r0 + (r1 - r0) * (z - z0) / max(z1 - z0, 1e-9)
    return 0.0


def surface(theta, z, lift=0.0):
    r = radius_at(z)
    s, c = math.sin(theta), math.cos(theta)
    p = Vector((r * s, -r * SY * c, z))
    slope = (radius_at(z + 0.004) - radius_at(z - 0.004)) / 0.008
    n = Vector((s, -c / SY, -slope)).normalized()
    return p + n * lift, n


def corselet_point(theta, v, lift=0.0):
    s, c = math.sin(theta), math.cos(theta)
    ex = math.copysign(abs(s) ** 0.86, s)
    ey = math.copysign(abs(c) ** 0.9, c)
    front = max(c, 0.0) ** 3
    back = max(-c, 0.0) ** 3
    rim_z = 0.058 - 0.052 * front - 0.040 * back
    a = v * math.pi / 2
    out = math.sin(a) ** 1.05
    drop = (1 - math.cos(a)) ** 0.92 * 0.72 + v**2.2 * 0.28
    nx, ny = 0.124, 0.124 * SY
    rx = 0.208
    ry = 0.162 + 0.014 * front
    x = ex * (nx + (rx - nx) * out)
    y = -ey * (ny + (ry - ny) * out)
    z = NECK_Z - (NECK_Z - rim_z) * drop
    p = Vector((x, y, z))
    if lift:
        du = corselet_point(theta + 0.01, v) - corselet_point(theta - 0.01, v)
        v0, v1 = max(v - 0.01, 0), min(v + 0.01, 1)
        dv = corselet_point(theta, v1) - corselet_point(theta, v0)
        n = dv.cross(du).normalized()
        if n.dot(Vector((p.x, p.y, 0.05))) < 0:
            n = -n
        p = p + n * lift
    return p


def corselet_normal(theta, v):
    return (corselet_point(theta, v, 0.01) - corselet_point(theta, v)).normalized()


def corselet(level):
    cols, rows = (112, 20) if level > 1 else (96, 20)
    if geo.web():
        cols, rows = 40, 9
    grid = [
        [corselet_point(math.tau * i / cols, j / (rows - 1), 1e-9) for i in range(cols)]
        for j in range(rows)
    ]
    body = geo.Mesh().add(*geo.shell(grid, 0.0055, True))
    geo.obj("corselet_plate", body, "corselet", "copper", 50)
    if level == 1:
        return
    n = 112 if geo.web() else 128
    bead = [corselet_point(math.tau * i / n, 1.0, 0.0005) for i in range(n)]
    geo.obj(
        "corselet_rim_bead",
        geo.Mesh().add(*geo.tube(bead, 0.0058, 10, closed=True)),
        "corselet",
        "brass",
    )
    brails()
    if level > 2:
        corselet_hardware()


def brails():
    gap = math.radians(2.2)
    names = ["brail_front", "brail_side_right", "brail_back", "brail_side_left"]
    cols = 12 if geo.web() else 30
    rows = (0.86, 0.975) if geo.web() else (0.84, 0.86, 0.90, 0.94, 0.975)
    for k, name in enumerate(names):
        a0 = math.radians(-45 + 90 * k) + gap
        a1 = math.radians(45 + 90 * k) - gap
        angles = [a0 + (a1 - a0) * i / cols for i in range(cols + 1)]
        grid = [[corselet_point(a, v, 0.0058) for a in angles] for v in rows]
        grid.insert(0, [corselet_point(a, 0.835, 0.002) for a in angles])
        grid.append([corselet_point(a, 0.985, 0.002) for a in angles])
        mesh = geo.Mesh().add(*geo.shell(grid, 0.0065, False))
        geo.obj(name, mesh, "corselet", "brass")


def corselet_hardware():
    gap = math.radians(2.2)
    nuts = geo.Mesh()
    for k in range(4):
        a0 = math.radians(-45 + 90 * k) + gap
        a1 = math.radians(45 + 90 * k) - gap
        for i, f in enumerate((0.17, 0.5, 0.83)):
            t = a0 + (a1 - a0) * f
            m = geo.frame(corselet_point(t, 0.915, 0.0062), corselet_normal(t, 0.915))
            hw.wing_nut(nuts, m, 1.12, math.radians(28 + 17 * ((k * 3 + i) % 4)))
    geo.obj("brail_wing_nuts", nuts, "hardware", "brass")
    rivets = geo.Mesh()
    for i in range(40):
        t = math.tau * (i + 0.5) / 40
        m = geo.frame(corselet_point(t, 0.775, 0.0008), corselet_normal(t, 0.775))
        hw.rivet(rivets, m, 0.0032)
    geo.obj("corselet_seam_rivets", rivets, "hardware", "copper")


def neck(level):
    if level == 1:
        for name, r, z0, z1 in (
            ("neck_flange", 0.146, 0.152, 0.172),
            ("neck_ring", 0.127, 0.170, 0.198),
        ):
            prof = geo.fillet([(0.1, z0), (r, z0), (r, z1), (0.1, z1)], 0.004, 2)
            m = geo.Mesh().add(*geo.lathe(prof, 72, sy=SY))
            geo.obj(name, m, "neck", "brass")
        return
    pts = [(0.100, 0.150), (0.149, 0.150), (0.149, 0.170), (0.134, 0.170)]
    pts += [(0.134, 0.176), (0.128, 0.176), (0.128, 0.180), (0.134, 0.182)]
    pts += [(0.134, 0.191), (0.124, 0.193), (0.121, 0.201), (0.108, 0.201)]
    pts += [(0.100, 0.190)]
    if not geo.web():
        pts = geo.fillet(pts, 0.0022, 2)
    ring = geo.Mesh().add(*geo.lathe(pts, 88, sy=SY))
    geo.obj("neck_ring_stepped", ring, "neck", "brass")
    seal = [(0.12, 0.1475), (0.1455, 0.1475), (0.1455, 0.153), (0.12, 0.153)]
    if not geo.web():
        seal = geo.fillet(seal, 0.002, 2)
    gasket = geo.Mesh().add(*geo.lathe(seal, 96, sy=SY))
    geo.obj("neck_gasket", gasket, "neck", "rubber")
    lugs = geo.Mesh()
    for i in range(6):
        a = math.tau * i / 6 + math.radians(18)
        radial = Vector((math.sin(a), -math.cos(a) / SY, 0)).normalized()
        pos = (0.134 * math.sin(a), -0.134 * SY * math.cos(a), 0.1865)
        outline = [(-0.014, -0.0045), (0.014, -0.0045), (0.012, 0.0045), (-0.012, 0.0045)]
        lugs.add(*geo.prism(outline, 0.008, 0.0018), matrix=geo.frame(pos, radial))
    geo.obj("neck_thread_lugs", lugs, "neck", "brass")
    if level < 3:
        return
    bolts = geo.Mesh()
    for i in range(16):
        a = math.tau * (i + 0.5) / 16
        pos = (0.1417 * math.sin(a), -0.1417 * SY * math.cos(a), 0.170)
        hw.hex_bolt(bolts, geo.frame(pos, (0, 0, 1)), 0.0052, i * 0.7)
    geo.obj("neck_flange_bolts", bolts, "hardware", "brass")


def bonnet_mesh():
    if geo.web():
        return bonnet_web.mesh(bonnet_profile(24), SY)
    prof = bonnet_profile(5)
    inner = [(max(r - 0.004, 0.0), z - 0.004) for r, z in reversed(prof)]
    return geo.Mesh().add(*geo.lathe(prof + inner, 96, sy=SY, scale=False))


def bonnet(level):
    ob = geo.obj("bonnet_spun_copper", bonnet_mesh(), "bonnet", "copper", 60)
    bm = bmesh.new()
    bm.from_mesh(ob.data)
    bmesh.ops.triangulate(bm, faces=bm.faces, quad_method="FIXED", ngon_method="EAR_CLIP")
    bm.to_mesh(ob.data)
    bm.free()
    if level == 1:
        return
    band = [(radius_at(z) + d, z) for z, d in (
        (0.199, -0.002), (0.1995, 0.0024), (0.202, 0.0036), (0.214, 0.0036),
        (0.2165, 0.0024), (0.217, -0.002))]
    mesh = geo.Mesh().add(*geo.lathe(band, 112, sy=SY))
    geo.obj("bonnet_base_band", mesh, "bonnet", "brass")
    seams = geo.Mesh()
    for side in (-1, 1):
        path = [surface(side * math.radians(128), 0.215 + 0.19 * k / 30, 0.0002)[0]
                for k in range(31)]
        seams.add(*geo.tube(path, 0.0024, 8))
    geo.obj("bonnet_back_seams", seams, "bonnet", "copper")
    if level < 3:
        return
    rivets = geo.Mesh()
    for i in range(36):
        p, n = surface(math.tau * (i + 0.5) / 36, 0.208, 0.0034)
        hw.rivet(rivets, geo.frame(p, n), 0.0033)
    geo.obj("bonnet_band_rivets", rivets, "hardware", "brass")
    crown = geo.Mesh()
    for side in (-1, 1):
        for k in range(1, 12):
            p, n = surface(side * math.radians(134), 0.222 + 0.0155 * k, 0.0002)
            hw.rivet(crown, geo.frame(p, n), 0.0027)
    geo.obj("bonnet_seam_rivets", crown, "hardware", "copper")
