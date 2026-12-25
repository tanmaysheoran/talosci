import math

from mathutils import Matrix

import geo


def rot(a):
    return Matrix.Rotation(a, 4, "Z")


def rivet(mesh, m, r=0.0035):
    if geo.web():
        prof = [(r, -0.001), (r * 0.72, r * 0.62), (0, r * 0.82)]
        mesh.add(*geo.lathe(prof, 5, closed=False, scale=False), matrix=m)
        return
    prof = [(0, -0.002), (r, -0.002), (r, 0.0006), (r * 0.82, r * 0.5)]
    prof += [(r * 0.48, r * 0.74), (0, r * 0.82)]
    mesh.add(*geo.lathe(prof, 8, closed=False, scale=False), matrix=m)


def hex_bolt(mesh, m, r=0.0055, spin=0.0):
    w = r * 1.45
    washer = [(w, -0.002), (w, 0.0009), (w * 0.86, 0.0017), (0, 0.0017)]
    h = r * 0.95
    head = [(r, 0.001), (r, h * 0.78), (r * 0.8, h), (r * 0.45, h)]
    head += [(r * 0.45, h + r * 0.28), (r * 0.3, h + r * 0.42), (0, h + r * 0.42)]
    if geo.web():
        washer = [(w, -0.001), (w, 0.0017), (0, 0.0017)]
        head = [(r, 0.001), (r, h * 0.8), (r * 0.75, h), (0, h)]
    mesh.add(*geo.lathe(washer, 8 if geo.web() else 16, closed=False, scale=False), matrix=m)
    mesh.add(*geo.lathe(head, 6, closed=False), matrix=m @ rot(spin))


def wing_nut(mesh, m, s=1.0, spin=0.0):
    m = m @ Matrix.Scale(1.12, 4)
    low = geo.web()
    washer = [(0.0095, -0.002), (0.0095, 0.001), (0.0082, 0.0022), (0, 0.0022)]
    mesh.add(*geo.lathe(washer, 10 if low else 18, closed=False, scale=False), matrix=m)
    base = m @ rot(spin)
    boss = [(0.0062, 0.001), (0.0054, 0.0095), (0.0042, 0.011), (0.0027, 0.011)]
    boss += [(0.0027, 0.0155), (0.0018, 0.0166), (0, 0.0166)]
    if low:
        boss = [(0.0062, 0.001), (0.0052, 0.0105), (0.0027, 0.011), (0.0024, 0.0165), (0, 0.0165)]
    boss = [(r * s, z * s) for r, z in boss]
    mesh.add(*geo.lathe(boss, 6 if low else 12, closed=False, scale=False), matrix=base)
    wing = [(0.0036, 0.003), (0.0075, 0.0045), (0.0125, 0.0085), (0.0152, 0.0135)]
    wing += [(0.0148, 0.0175), (0.012, 0.0188), (0.0085, 0.0165), (0.006, 0.0115)]
    wing += [(0.0036, 0.0095)]
    if low:
        wing = [wing[0], wing[2], wing[3], wing[5], wing[7], wing[8]]
    stand = Matrix.Rotation(math.pi / 2, 4, "X")
    for side in (1, -1):
        outline = [(x * s * side, y * s) for x, y in wing]
        mesh.add(*geo.prism(outline, 0.0036 * s, 0.0011 * s), matrix=base @ stand)


def coupling(mesh, m, r=0.018, length=0.03):
    hexr = r * 1.18
    prof = [(0, 0), (r, 0), (r, length * 0.3), (r * 0.86, length * 0.36)]
    prof += [(r * 0.86, length * 0.66), (r * 0.72, length * 0.7)]
    for k in range(2 if geo.web() else 4):
        z = length * (0.72 + 0.07 * k)
        prof += [(r * 0.8, z + length * 0.02), (r * 0.7, z + length * 0.055)]
    prof += [(r * 0.62, length), (r * 0.42, length), (r * 0.42, length * 0.8)]
    prof += [(0, length * 0.8)]
    mesh.add(*geo.lathe(prof, 28, closed=False), matrix=m)
    nut = [(r * 0.8, length * 0.38), (hexr * 0.94, length * 0.38), (hexr, length * 0.43)]
    nut += [(hexr, length * 0.59), (hexr * 0.94, length * 0.64), (r * 0.8, length * 0.64)]
    mesh.add(*geo.lathe(nut, 6), matrix=m)


def knob(mesh, m, r, z0, z1, teeth=24):
    teeth = 10 if geo.web() else teeth
    bev = (z1 - z0) * 0.18
    pts = [(0.0, z0), (r - bev, z0), (r, z0 + bev), (r, z1 - bev)]
    pts += [(r - bev, z1), (r * 0.72, z1), (r * 0.62, z1 - bev), (r * 0.3, z1 - bev)]
    pts += [(r * 0.22, z1 + bev), (0.0, z1 + bev * 1.3)]
    verts, faces = geo.lathe(pts, teeth * 2, closed=False, scale=False)
    out = []
    for v in verts:
        x, y, z = v
        if math.hypot(x, y) > r * 0.9:
            i = round(math.atan2(y, x) / (math.pi / teeth))
            k = 1.0 if i % 2 == 0 else 0.915
            v = (x * k, y * k, z)
        out.append(v)
    mesh.add(out, faces, matrix=m)
