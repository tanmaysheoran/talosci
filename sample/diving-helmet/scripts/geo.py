import math

import bmesh
import bpy
from mathutils import Matrix, Vector

TAU = math.tau
Q = 1.0


def web():
    return Q < 0.9


def res(n, low=8):
    if n <= low:
        return n
    return max(low, int(round(n * Q / 2)) * 2)


def frame(origin, axis, up=(0, 0, 1)):
    z = Vector(axis).normalized()
    u = Vector(up)
    if abs(z.dot(u.normalized())) > 0.98:
        u = Vector((0, 1, 0))
    x = u.cross(z).normalized()
    y = z.cross(x).normalized()
    m = Matrix((x, y, z)).transposed().to_4x4()
    m.translation = Vector(origin)
    return m


class Mesh:
    def __init__(self):
        self.verts = []
        self.faces = []

    def add(self, verts, faces, matrix=None):
        base = len(self.verts)
        m = matrix or Matrix.Identity(4)
        self.verts.extend(m @ Vector(v) for v in verts)
        self.faces.extend([base + i for i in f] for f in faces)
        return self


def obj(name, mesh, coll, role, sharp=38):
    data = bpy.data.meshes.new(name)
    data.from_pydata(mesh.verts, [], mesh.faces)
    data.validate()
    bm = bmesh.new()
    bm.from_mesh(data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=2e-6)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(data)
    bm.free()
    data.shade_smooth()
    data.set_sharp_from_angle(angle=math.radians(52 if web() else sharp))
    ob = bpy.data.objects.new(name, data)
    ob["role"] = role
    collection(coll).objects.link(ob)
    return ob


def collection(name):
    c = bpy.data.collections.get(name)
    if c is None:
        c = bpy.data.collections.new(name)
        bpy.context.scene.collection.children.link(c)
    return c


def fillet(points, radius, steps=3, closed=True):
    steps = 1 if web() else steps
    pts = [Vector(p) for p in points]
    out = []
    n = len(pts)
    for i, p in enumerate(pts):
        if not closed and i in (0, n - 1):
            out.append(tuple(p))
            continue
        a, b = pts[i - 1] - p, pts[(i + 1) % n] - p
        cut = min(radius, a.length * 0.45, b.length * 0.45)
        if cut < 1e-6 or a.angle(b, math.pi) > math.radians(165):
            out.append(tuple(p))
            continue
        s, e = p + a.normalized() * cut, p + b.normalized() * cut
        for k in range(steps + 1):
            t = k / steps
            out.append(tuple(s * (1 - t) ** 2 + p * 2 * t * (1 - t) + e * t * t))
    return out


def lathe(profile, seg=48, sx=1.0, sy=1.0, closed=True, scale=True):
    seg = res(seg) if scale else seg
    verts, rings, faces = [], [], []
    for r, z in profile:
        if r < 1e-6:
            rings.append([len(verts)] * seg)
            verts.append((0, 0, z))
            continue
        rings.append(list(range(len(verts), len(verts) + seg)))
        for i in range(seg):
            a = TAU * i / seg
            verts.append((r * math.cos(a) * sx, r * math.sin(a) * sy, z))
    count = len(rings) if closed else len(rings) - 1
    for k in range(count):
        a, b = rings[k], rings[(k + 1) % len(rings)]
        for i in range(seg):
            j = (i + 1) % seg
            f = list(dict.fromkeys((a[i], a[j], b[j], b[i])))
            if len(f) > 2:
                faces.append(f)
    return verts, faces


def disc_solid(r, z0, z1, bevel, seg=32):
    pts = [(0.0, z0), (r, z0), (r, z1), (0.0, z1)]
    return lathe(fillet(pts, bevel, 2), seg)


def torus(major, minor, seg=48, sides=10):
    sides = 5 if web() else sides
    prof = [
        (major + minor * math.cos(TAU * i / sides), minor * math.sin(TAU * i / sides))
        for i in range(sides)
    ]
    return lathe(prof, seg)


def tube(path, radius, sides=10, closed=False):
    sides = 5 if web() else sides
    pts = [Vector(p) for p in path]
    if web() and len(pts) > 8:
        step = 4 if len(pts) > 60 else 3 if len(pts) > 24 else 2
        last = pts[-1]
        pts = pts[::step]
        if not closed and (pts[-1] - last).length > 1e-6:
            pts.append(last)
    n = len(pts)
    verts, faces, normal = [], [], None
    for i, p in enumerate(pts):
        a = pts[(i - 1) % n] if closed or i > 0 else p
        b = pts[(i + 1) % n] if closed or i < n - 1 else p
        t = (b - a).normalized()
        if normal is None:
            normal = t.orthogonal().normalized()
        normal = (normal - t * normal.dot(t)).normalized()
        side = t.cross(normal)
        for k in range(sides):
            a_ = TAU * k / sides
            verts.append(p + (normal * math.cos(a_) + side * math.sin(a_)) * radius)
    for i in range(n if closed else n - 1):
        j = (i + 1) % n
        for k in range(sides):
            m = (k + 1) % sides
            faces.append([i * sides + k, i * sides + m, j * sides + m, j * sides + k])
    if not closed:
        faces.append(list(range(sides))[::-1])
        faces.append(list(range((n - 1) * sides, n * sides)))
    return verts, faces


def spline(points, per=8, closed=False):
    p = [Vector(q) for q in points]
    n = len(p)
    out = []
    for i in range(n if closed else n - 1):
        p0 = p[(i - 1) % n] if closed or i > 0 else p[0] * 2 - p[1]
        p3 = p[(i + 2) % n] if closed or i + 2 < n else p[-1] * 2 - p[-2]
        p1, p2 = p[i], p[(i + 1) % n]
        for k in range(per):
            t = k / per
            out.append(
                0.5
                * (
                    2 * p1
                    + (p2 - p0) * t
                    + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t * t
                    + (3 * p1 - p0 - 3 * p2 + p3) * t**3
                )
            )
    if not closed:
        out.append(p[-1])
    return out


def prism(outline, depth, bevel):
    bm = bmesh.new()
    face = bm.faces.new([bm.verts.new((x, y, -depth / 2)) for x, y in outline])
    ext = bmesh.ops.extrude_face_region(bm, geom=[face])
    top = [v for v in ext["geom"] if isinstance(v, bmesh.types.BMVert)]
    bmesh.ops.translate(bm, verts=top, vec=(0, 0, depth))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if bevel and not web():
        sharp = [e for e in bm.edges if e.calc_face_angle(0) > 1.0]
        bmesh.ops.bevel(
            bm, geom=sharp, offset=bevel, segments=2, affect="EDGES", profile=0.5
        )
    bm.verts.index_update()
    verts = [v.co.copy() for v in bm.verts]
    faces = [[v.index for v in f.verts] for f in bm.faces]
    bm.free()
    return canonical(verts, faces)


def canonical(verts, faces):
    verts = [Vector([round(c, 7) for c in v]) for v in verts]
    order = sorted(range(len(verts)), key=lambda i: tuple(verts[i]))
    index = {old: new for new, old in enumerate(order)}
    out = []
    for face in faces:
        f = [index[i] for i in face]
        k = f.index(min(f))
        out.append(f[k:] + f[:k])
    return [verts[i] for i in order], sorted(out)


def shell(grid, thickness, closed_u):
    rows, cols = len(grid), len(grid[0])
    normals = []
    for j in range(rows):
        row = []
        for i in range(cols):
            a = grid[j][(i + 1) % cols if closed_u else min(i + 1, cols - 1)]
            b = grid[j][(i - 1) % cols if closed_u else max(i - 1, 0)]
            c = grid[min(j + 1, rows - 1)][i]
            d = grid[max(j - 1, 0)][i]
            row.append((c - d).cross(a - b).normalized())
        normals.append(row)
    verts = [p for r in grid for p in r]
    verts += [
        grid[j][i] - normals[j][i] * thickness for j in range(rows) for i in range(cols)
    ]
    off, faces = rows * cols, []
    span = cols if closed_u else cols - 1
    for j in range(rows - 1):
        for i in range(span):
            k = (i + 1) % cols
            q = [j * cols + i, (j + 1) * cols + i, (j + 1) * cols + k, j * cols + k]
            faces.append(q)
            faces.append([v + off for v in q[::-1]])
    for j in (0, rows - 1):
        for i in range(span):
            k = (i + 1) % cols
            a, b = j * cols + i, j * cols + k
            faces.append([a, b, b + off, a + off])
    if not closed_u:
        for i in (0, cols - 1):
            for j in range(rows - 1):
                a, b = j * cols + i, (j + 1) * cols + i
                faces.append([a, b, b + off, a + off])
    return verts, faces
