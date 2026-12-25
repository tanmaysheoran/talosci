import math

import bpy
from mathutils import Vector

import body

DENTS = [
    (48, 0.367, 0.044, 0.0100, 0.95),
    (-52, 0.376, 0.031, 0.0062, 0.9),
    (105, 0.372, 0.033, 0.0068, 1.2),
    (178, 0.362, 0.036, 0.0064, 0.85),
]


def apply():
    ob = bpy.data.objects["bonnet_spun_copper"]
    centres = []
    for deg, z, radius, depth, stretch in DENTS:
        p, n = body.surface(math.radians(deg), z)
        side = n.cross(Vector((0, 0, 1))).normalized()
        up = side.cross(n).normalized()
        centres.append((p, n, side, up, radius, depth, stretch))
    moved = 0
    for v in ob.data.vertices:
        offset = Vector()
        for p, n, side, up, radius, depth, stretch in centres:
            d = v.co - p
            u, w, h = d.dot(side) / stretch, d.dot(up), d.dot(n)
            x = math.sqrt(u * u + w * w + (h * 0.5) ** 2)
            x *= 1 + 0.13 * math.sin(3 * math.atan2(w, u) + radius * 400)
            t = x / radius
            if t < 1.25:
                fall = min(max((t - 0.36) / 0.64, 0.0), 1.0)
                lip = max(1 - ((t - 1.0) / 0.25) ** 2, 0.0) ** 2
                offset -= n * depth * (1 - fall * fall * (3 - 2 * fall) - 0.13 * lip)
        if offset.length:
            v.co += offset
            moved += 1
    ob.data.update()
    for other in bpy.context.scene.objects:
        if other.type != "MESH" or other == ob:
            continue
        for p, _, _, _, radius, depth, _ in centres:
            gap = min((v.co - p).length for v in other.data.vertices) - radius * 1.05
            if gap < 0:
                print(f"DENT_OVERLAP {other.name} {gap:.4f} at {tuple(p)}")
    print("DENTED vertices", moved)
