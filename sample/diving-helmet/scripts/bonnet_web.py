import math

import geo

SPACING = 0.0030


def resample(profile, spacing):
    lengths = [0.0]
    for (r0, z0), (r1, z1) in zip(profile, profile[1:]):
        lengths.append(lengths[-1] + math.hypot(r1 - r0, z1 - z0))
    count = math.ceil(lengths[-1] / spacing)
    out, k = [], 0
    for i in range(count + 1):
        s = lengths[-1] * i / count
        while k < len(profile) - 2 and lengths[k + 1] < s:
            k += 1
        t = (s - lengths[k]) / max(lengths[k + 1] - lengths[k], 1e-12)
        (r0, z0), (r1, z1) = profile[k], profile[k + 1]
        out.append((r0 + (r1 - r0) * t, z0 + (z1 - z0) * t))
    return out


def mesh(profile, sy):
    out = geo.Mesh()
    rings = []
    for r, z in resample(profile, SPACING):
        n = max(6, math.ceil(math.tau * r * sy / SPACING)) if r > 1e-4 else 1
        start = len(out.verts)
        for i in range(n):
            a = math.tau * i / n
            out.verts.append((r * math.cos(a), r * math.sin(a) * sy, z))
        rings.append(list(range(start, start + n)))
    for a, b in zip(rings, rings[1:]):
        out.faces.extend(stitch(a, b))
    return out


def stitch(a, b):
    n, m = len(a), len(b)
    if m == 1:
        return [[a[i], a[(i + 1) % n], b[0]] for i in range(n)]
    faces, i, j = [], 0, 0
    while i < n or j < m:
        if j >= m or (i < n and (i + 1) / n <= (j + 1) / m):
            faces.append([a[i % n], a[(i + 1) % n], b[j % m]])
            i += 1
        else:
            faces.append([a[i % n], b[(j + 1) % m], b[j % m]])
            j += 1
    return faces
