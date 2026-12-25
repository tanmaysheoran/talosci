import math

from mathutils import Matrix, Vector

import body
import geo
import hardware as hw


def boss_at(mesh, theta_deg, z, r, height):
    p, n = body.surface(math.radians(theta_deg), z)
    m = geo.frame(p, n)
    pts = [(0.0, -0.014), (r * 1.25, -0.014), (r * 1.25, 0.004), (r, 0.0075)]
    pts += [(r, height - 0.002), (r - 0.0025, height), (0.0, height)]
    mesh.add(*geo.lathe(pts, 36, closed=False), matrix=m)
    for i in range(6):
        a = math.tau * i / 6 + 0.3
        local = Matrix.Translation(
            (r * 1.12 * math.cos(a), r * 1.12 * math.sin(a), 0.0046)
        )
        hw.rivet(mesh, m @ local, 0.0022)
    return p, n, m


def exhaust_valve():
    mesh = geo.Mesh()
    _, _, m = boss_at(mesh, 66, 0.232, 0.019, 0.022)
    hw.knob(mesh, m, 0.0245, 0.020, 0.034)
    hw.hex_bolt(mesh, m @ Matrix.Translation((0, 0, 0.035)), 0.006, 0.4)
    geo.obj("valve_exhaust", mesh, "fittings", "brass", 32)


def petcock():
    mesh = geo.Mesh()
    _, n, m = boss_at(mesh, -46, 0.229, 0.009, 0.018)
    end = m @ Vector((0, 0, 0.014))
    drop = [end, end + n * 0.012, end + n * 0.017 + Vector((0, 0, -0.008)),
            end + n * 0.018 + Vector((0, 0, -0.020))]
    mesh.add(*geo.tube(geo.spline(drop, 8), 0.0045, 12))
    stem = end + Vector((0, 0, 0.010))
    mesh.add(*geo.tube([end, stem + Vector((0, 0, 0.006))], 0.0032, 10))
    side = n.cross(Vector((0, 0, 1))).normalized()
    top = stem + Vector((0, 0, 0.007))
    mesh.add(*geo.tube([top - side * 0.013, top + side * 0.013], 0.0033, 10))
    geo.obj("valve_spit_cock", mesh, "fittings", "brass")


def air_inlet():
    mesh = geo.Mesh()
    p, n, _ = boss_at(mesh, 148, 0.318, 0.023, 0.018)
    flat = Vector((n.x, n.y, 0)).normalized()
    path = [p + n * 0.012, p + n * 0.040, p + n * 0.040 + flat * 0.022
            + Vector((0, 0, -0.018)), p + flat * 0.066 + Vector((0, 0, -0.050))]
    mesh.add(*geo.tube(geo.spline(path, 10), 0.0165, 20))
    end_dir = Vector((flat.x * 0.12, flat.y * 0.12, -1)).normalized()
    hw.coupling(mesh, geo.frame(path[-1] - end_dir * 0.004, end_dir), 0.021, 0.042)
    geo.obj("air_inlet_elbow", mesh, "fittings", "brass")


def phone_gland():
    mesh = geo.Mesh()
    _, _, m = boss_at(mesh, -142, 0.300, 0.017, 0.020)
    hw.coupling(mesh, m @ Matrix.Translation((0, 0, 0.018)), 0.014, 0.028)
    geo.obj("telephone_gland", mesh, "fittings", "brass")


def eyelet():
    mesh = geo.Mesh()
    base = [(0.0, 0.414), (0.036, 0.414), (0.036, 0.425), (0.030, 0.4305)]
    base += [(0.017, 0.432), (0.015, 0.441), (0.011, 0.444), (0.0, 0.444)]
    mesh.add(*geo.lathe(base, 40, closed=False))
    eye = geo.torus(0.0145, 0.0052, 40, 12)
    stand = Matrix.Translation((0, 0, 0.4555)) @ Matrix.Rotation(math.radians(20), 4, "Z")
    mesh.add(*eye, matrix=stand @ Matrix.Rotation(math.pi / 2, 4, "X"))
    for i in range(8):
        a = math.tau * i / 8
        pos = (0.027 * math.cos(a), 0.027 * math.sin(a), 0.4305)
        hw.rivet(mesh, geo.frame(pos, (0, 0, 1)), 0.0028)
    geo.obj("lifting_eyelet", mesh, "fittings", "brass")


def all_fittings():
    exhaust_valve()
    petcock()
    air_inlet()
    phone_gland()
    eyelet()
