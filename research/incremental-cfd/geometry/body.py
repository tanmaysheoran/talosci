"""Chassis and bodywork for an open, W12-inspired 2021 Formula One research model.

This is a generic research shape. It contains no proprietary team geometry,
logos or livery artwork. Units are millimetres: x runs front to rear, y is
lateral (positive is the car's right-hand side here, mirrored for the left),
z is up, and the road is z = 0. The front axle is at x = 0 and the rear axle
at x = 3700.

``build()`` returns ``(name, group, material, cadquery.Solid)`` tuples. Each
solid is a separate part. Parts overlap slightly where they join so that
nothing floats. They are not fused together.
"""

import itertools
import math

import cadquery as cq
from OCP.gp import gp_Dir, gp_Lin, gp_Pnt
from OCP.IntCurvesFace import IntCurvesFace_ShapeIntersector
from OCP.StdFail import StdFail_NotDone

V = cq.Vector

# ---------------------------------------------------------------------------
# Reference layout (shared with the wing, suspension and wheel modules)
# ---------------------------------------------------------------------------
NOSE_TIP_X = -1050.0
PYLON_MOUNT = (-960.0, 65.0, 260.0)  # front-wing pylon tops, y = +/-65
REAR_AXLE_X = 3700.0
TYRE_R = 335.0

FLOOR_Z0, FLOOR_Z1 = 50.0, 65.0  # floor plate underside / top
PLANK_Z0 = 40.0  # plank underside, the lowest point of the car
DIFF_X0, DIFF_X1 = 3150.0, 3900.0
DIFF_RISE = 150.0  # roof climbs from z 50 to z 200 at x 3900
DIFF_HALF_W = 520.0
DIFF_T = 15.0
GEARBOX_W = 170.0

# ---------------------------------------------------------------------------
# Cross-section tables
# ---------------------------------------------------------------------------
# Spine: nose -> monocoque -> engine cover.
# (x, max_width, z_bottom, z_top, top_exponent, bottom_exponent, top_width_scale)
# The bulkhead at x -200..0 is tall enough to hold the front suspension
# pickups (x -190..280, |y| 120..130, z 290..500).
SPINE = [
    (-1050, 150, 226, 312, 2.4, 3.0, 0.88),
    (-1036, 160, 225, 320, 2.5, 3.2, 0.88),
    (-1000, 168, 225, 327, 2.5, 3.4, 0.88),
    (-850, 178, 226, 346, 2.5, 3.4, 0.87),
    (-600, 210, 230, 395, 2.6, 3.5, 0.86),
    (-350, 300, 236, 470, 2.8, 3.6, 0.85),
    (-200, 385, 241, 528, 2.9, 3.7, 0.85),
    (0, 420, 245, 555, 3.0, 3.8, 0.84),
    (350, 495, 214, 612, 3.2, 4.0, 0.84),
    (700, 550, 158, 646, 3.4, 4.0, 0.84),
    (1000, 580, 96, 668, 3.5, 4.0, 0.85),
    (1250, 600, 58, 682, 3.5, 4.0, 0.85),
    (1550, 625, 55, 694, 3.5, 4.0, 0.86),
    (1850, 636, 55, 708, 3.4, 4.0, 0.84),
    (2100, 586, 55, 730, 3.0, 4.0, 0.72),
    (2400, 475, 55, 752, 2.6, 4.0, 0.55),
    (2750, 357, 56, 690, 2.4, 4.0, 0.50),
    (3050, 264, 58, 610, 2.4, 4.0, 0.55),
    (3300, 196, 70, 540, 2.4, 4.0, 0.62),
    (3550, 150, 112, 470, 2.4, 4.0, 0.70),
]
NOSE_END_X, MONO_END_X = 0.0, 2100.0

# Airbox / roll-hoop pod sitting on the spine.
AIRBOX = [
    (2060, 214, 660, 942, 2.6, 4.0, 0.42),
    (2140, 229, 650, 950, 2.6, 4.0, 0.42),
    (2350, 207, 640, 930, 2.5, 4.0, 0.45),
    (2650, 148, 610, 860, 2.4, 4.0, 0.50),
    (2950, 92, 560, 755, 2.4, 4.0, 0.55),
    (3250, 44, 450, 545, 2.4, 4.0, 0.60),
]
AIRBOX_INTAKE = (146, 790, 915)  # width, z_bottom, z_top of the dark intake

# Right-hand sidepod. The inner edge sits deep inside the spine.
# (x, y_inner, y_outer, z_bottom, z_top, top_exp, bottom_exp, top_scale, undercut)
SIDEPOD = [
    (1620, 230, 615, 300, 650, 3.0, 3.0, 0.94, 0.90),
    (1700, 220, 626, 225, 659, 3.0, 3.0, 0.93, 0.80),
    (1850, 200, 630, 118, 663, 3.0, 3.0, 0.92, 0.68),
    # Allow for spline sag between stations without entering the airflow
    # beneath the floor or the rising diffuser roof.
    (2050, 170, 618, 60, 652, 3.0, 3.2, 0.92, 0.60),
    (2350, 140, 582, 60, 616, 2.8, 3.2, 0.90, 0.58),
    (2700, 100, 500, 60, 541, 2.6, 3.0, 0.88, 0.60),
    (3000, 60, 400, 62, 452, 2.6, 3.0, 0.86, 0.65),
    (3250, 30, 300, 70, 372, 2.5, 3.0, 0.84, 0.70),
    (3450, 0, 135, 100, 292, 2.4, 3.0, 0.82, 0.80),
]
INLET_INSET = 22.0
INLET_DEPTH = 70.0

# Silver shoulder split line on the sidepods: (x, z)
SHOULDER_LINE = [
    (1500, 570),
    (1850, 585),
    (2050, 575),
    (2350, 545),
    (2700, 480),
    (3000, 405),
    (3250, 335),
    (3480, 265),
    (3700, 230),
]
# Teal pinstripe line along the nose and chassis flank: (x, z)
NOSE_STRIPE_LINE = [
    (-1010, 284),
    (-600, 326),
    (-300, 372),
    (0, 420),
    (300, 444),
    (700, 452),
    (1250, 445),
]

# Cockpit opening, right half (x, y), mirrored for the left.
COCKPIT_HALF = [
    (1350, 0),
    (1356, 70),
    (1380, 140),
    (1430, 195),
    (1510, 232),
    (1620, 248),
    (1800, 250),
    (1930, 240),
    (1995, 205),
    (2025, 130),
    (2032, 0),
]
COCKPIT_FLOOR_Z = 470.0
HELMET_C = (1880.0, 0.0, 770.0)
HELMET_R = (140.0, 112.0, 128.0)

# Floor planform, right half, from the leading edge to the diffuser notch.
FLOOR_HALF = [
    (450, 340),
    (540, 700),
    (680, 800),
    (2750, 800),
    (3290, 570),
    (3290, DIFF_HALF_W),
    (DIFF_X0, DIFF_HALF_W),
]
FLOOR_TAPER = 28.0


# ---------------------------------------------------------------------------
# Small geometry helpers
# ---------------------------------------------------------------------------
def _one(shape):
    """Return the largest solid in ``shape`` as a cq.Solid."""
    solids = shape.Solids()
    if not solids:
        raise ValueError("operation produced no solid")
    return max(solids, key=lambda s: s.Volume())


def _mirror(solid):
    return _one(solid.mirror("XZ"))


def _interp(table, x):
    """Piecewise-linear interpolation in a sorted [(x, v), ...] table."""
    if x <= table[0][0]:
        return table[0][1]
    for (x0, v0), (x1, v1) in itertools.pairwise(table):
        if x <= x1:
            return v0 + (v1 - v0) * (x - x0) / (x1 - x0)
    return table[-1][1]


def roof_z(x):
    """Underside of the diffuser roof."""
    t = max(0.0, (x - DIFF_X0) / (DIFF_X1 - DIFF_X0))
    return FLOOR_Z0 + DIFF_RISE * t**1.6


def diffuser_underside():
    """XZ vertices of the actual, piecewise-linear diffuser ceiling."""
    xs = [DIFF_X0 + (DIFF_X1 - DIFF_X0) * i / 24 for i in range(25)]
    return [(x, roof_z(x)) for x in xs]


def _resample(pts, n):
    """Resample a closed polyline to ``n`` points evenly spaced by arc length."""
    ring = pts + [pts[0]]
    seg = [math.dist(a, b) for a, b in itertools.pairwise(ring)]
    total = sum(seg)
    out, j, acc = [], 0, 0.0
    for k in range(n):
        s = total * k / n
        while acc + seg[j] < s:
            acc += seg[j]
            j += 1
        f = (s - acc) / seg[j] if seg[j] else 0.0
        a, b = ring[j], ring[j + 1]
        out.append((a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1])))
    return out


def _section(x, w, zb, zt, nt=2.5, nb=3.5, ts=1.0, yc=0.0, under=1.0, grow=0.0, npts=48):
    """Closed spline section in the plane x = const.

    A superellipse with separate top and bottom exponents. ``ts`` narrows the
    top relative to the bottom. ``under`` pulls in the lower outer (+y) flank
    to form an undercut. The shape is normalised so its widest point spans
    exactly ``w``. ``grow`` is an approximate normal offset. Every section
    starts at the bottom centre and runs the same way round, so lofts stay
    consistent.
    """
    unit = []
    m = 720
    for i in range(m):
        t = -0.5 * math.pi + 2.0 * math.pi * i / m
        c, s = math.cos(t), math.sin(t)
        n = nt if s >= 0 else nb
        yl = math.copysign(abs(c) ** (2.0 / n), c)
        zr = math.copysign(abs(s) ** (2.0 / n), s)
        yl *= 1.0 + (ts - 1.0) * 0.5 * (zr + 1.0)
        if yl > 0 and zr < 0:
            yl *= 1.0 - (1.0 - under) * (-zr) ** 1.5
        unit.append((yl, zr))
    k = 1.0 / max(abs(yl) for yl, _ in unit)
    a = 0.5 * w + grow
    b = 0.5 * (zt - zb) + grow
    zc = 0.5 * (zb + zt)
    dense = [(yc + a * k * yl, zc + b * zr) for yl, zr in unit]
    pts = _resample(dense, npts)
    edge = cq.Edge.makeSpline([V(x, y, z) for y, z in pts], periodic=True)
    return cq.Wire.assembleEdges([edge])


def _loft(wires):
    return _one(cq.Solid.makeLoft(wires, ruled=False))


def _spine(grow=0.0):
    return _loft(
        [_section(x, w, zb, zt, nt, nb, ts, grow=grow) for x, w, zb, zt, nt, nb, ts in SPINE]
    )


def _sidepod(grow=0.0):
    wires = []
    for x, yi, yo, zb, zt, nt, nb, ts, un in SIDEPOD:
        wires.append(
            _section(x, yo - yi, zb, zt, nt, nb, ts, yc=0.5 * (yi + yo), under=un, grow=grow)
        )
    return _loft(wires)


def _face(pts3d):
    return cq.Face.makeFromWires(cq.Wire.makePolygon([V(*p) for p in pts3d], close=True))


def _prism_xz(pts, y0, y1):
    """Polygon in the xz plane, extruded across y0..y1."""
    return cq.Solid.extrudeLinear(_face([(x, y0, z) for x, z in pts]), V(0, y1 - y0, 0))


def _prism_xy(pts, z0, z1):
    """Polygon in the xy plane, extruded across z0..z1."""
    return cq.Solid.extrudeLinear(_face([(x, y, z0) for x, y in pts]), V(0, 0, z1 - z0))


def _box(x0, x1, y0, y1, z0, z1):
    return cq.Solid.makeBox(x1 - x0, y1 - y0, z1 - z0, V(x0, y0, z0))


def _band_planform(center, thick):
    """Closed polygon of a strip of constant thickness around an open polyline."""
    left, right = [], []
    for i, (x, y) in enumerate(center):
        xa, ya = center[max(i - 1, 0)]
        xb, yb = center[min(i + 1, len(center) - 1)]
        dx, dy = xb - xa, yb - ya
        ln = math.hypot(dx, dy)
        nx, ny = -dy / ln, dx / ln
        left.append((x + 0.5 * thick * nx, y + 0.5 * thick * ny))
        right.append((x - 0.5 * thick * nx, y - 0.5 * thick * ny))
    return left + right[::-1]


def _vane(center, thick, profile, z_lo=0.0, z_hi=1200.0):
    """Thin curved vertical plate: plan strip intersected with a side profile."""
    plan = _prism_xy(_band_planform(center, thick), z_lo, z_hi)
    ys = [y for _, y in center]
    side = _prism_xz(profile, min(ys) - 200, max(ys) + 200)
    return _one(plan.intersect(side))


def _offset_polygon(pts, dists):
    """Miter offset of a closed CCW polygon. Edge i (pts[i] -> pts[i+1]) moves
    inward by dists[i]."""
    n = len(pts)
    lines = []
    for i in range(n):
        (x0, y0), (x1, y1) = pts[i], pts[(i + 1) % n]
        dx, dy = x1 - x0, y1 - y0
        ln = math.hypot(dx, dy)
        nx, ny = -dy / ln, dx / ln  # inward normal for a CCW polygon
        d = dists[i]
        lines.append(((x0 + nx * d, y0 + ny * d), (dx / ln, dy / ln)))
    out = []
    for i in range(n):
        (p, u), (q, v) = lines[i - 1], lines[i]
        den = u[0] * v[1] - u[1] * v[0]
        t = ((q[0] - p[0]) * v[1] - (q[1] - p[1]) * v[0]) / den
        out.append((p[0] + t * u[0], p[1] + t * u[1]))
    return out


def _stripe(shape, line, x0, x1, offset, height=9):
    """Sample the outside of the loft instead of subtracting near-coincident skins."""
    hit = IntCurvesFace_ShapeIntersector()
    hit.Load(shape.wrapped, 1e-6)

    def flank(x, z):
        hit.Perform(gp_Lin(gp_Pnt(x, 900, z), gp_Dir(0, -1, 0)), 0, 900)
        if not hit.NbPnt():
            raise ValueError(f"Trim misses the body at {x}, {z}")
        return max(hit.Pnt(i).Y() for i in range(1, hit.NbPnt() + 1))  # outer flank

    wires = []
    n = round((x1 - x0) / 45)
    for i in range(n + 1):
        x = x0 + (x1 - x0) * i / n
        z = _interp(line, x) + offset
        lower, upper = flank(x, z), flank(x, z + height)
        profile = [
            (x, lower - 4, z),
            (x, lower + 3, z),
            (x, upper + 3, z + height),
            (x, upper - 4, z + height),
        ]
        wires.append(cq.Wire.makePolygon(profile, close=True))
    return cq.Solid.makeLoft(wires, ruled=True)


def _tube(points, radius):
    """Circular tube swept along a smooth spline through ``points``."""
    path = cq.Edge.makeSpline([V(*p) for p in points])
    start = path.startPoint()
    prof = cq.Wire.makeCircle(radius, start, path.tangentAt(0))
    return _one(
        cq.Solid.sweep(prof, [], cq.Wire.assembleEdges([path]), makeSolid=True, isFrenet=True)
    )


def _ellipsoid(center, radii):
    m = cq.Matrix(
        [[radii[0], 0, 0, center[0]], [0, radii[1], 0, center[1]], [0, 0, radii[2], center[2]]]
    )
    return _one(cq.Solid.makeSphere(1.0, angleDegrees1=-90).transformGeometry(m))


def _cockpit_wire(z, offset=0.0):
    half = COCKPIT_HALF
    pts = half + [(x, -y) for x, y in reversed(half[1:-1])]
    # Scale the aperture about its centre. An OCCT offset of the periodic
    # spline can import as an open shell in STEP, despite a valid native cut.
    mid = (half[0][0] + half[-1][0]) / 2
    sx = 1 + offset / (mid - half[0][0])
    sy = 1 + offset / max(y for _, y in half)
    edge = cq.Edge.makeSpline([V(mid + (x - mid) * sx, y * sy, z) for x, y in pts], periodic=True)
    return cq.Wire.assembleEdges([edge])


def _cockpit_prism(z0, z1, offset=0.0):
    return cq.Solid.extrudeLinear(_cockpit_wire(z0, offset), [], V(0, 0, z1 - z0))


# ---------------------------------------------------------------------------
# Part builders
# ---------------------------------------------------------------------------
def _spine_parts():
    spine = _spine()
    nose = _one(spine.intersect(_box(-1200, NOSE_END_X, -600, 600, 0, 1200)))
    mono = _one(spine.intersect(_box(NOSE_END_X, MONO_END_X, -600, 600, 0, 1200)))
    cover = _one(spine.intersect(_box(MONO_END_X, 3700, -600, 600, 0, 1200)))

    # Cockpit: cut an opening, line it with a dark tub that follows the rim.
    outer = _cockpit_prism(COCKPIT_FLOOR_Z, 1100, offset=12.0)
    liner = _one(mono.intersect(outer).cut(_cockpit_prism(COCKPIT_FLOOR_Z + 20, 1100)))
    mono = _one(mono.cut(outer))

    # Teal pinstripes on both nose/chassis flanks (8 mm deep, 3 mm proud).
    stripe_r = _stripe(spine, NOSE_STRIPE_LINE, -1010, 1250, 0)
    return [
        ("nose", "body", "black", nose),
        ("monocoque", "body", "black", mono),
        ("engine_cover", "body", "black", cover),
        ("cockpit_liner", "cockpit", "graphite", liner),
        ("teal_pinstripe_nose_right", "body", "teal", stripe_r),
        ("teal_pinstripe_nose_left", "body", "teal", _mirror(stripe_r)),
    ]


def _airbox_parts():
    airbox = _loft([_section(x, w, zb, zt, nt, nb, ts) for x, w, zb, zt, nt, nb, ts in AIRBOX])
    x0, _, _, _, nt, nb, ts = AIRBOX[0]
    w, zb, zt = AIRBOX_INTAKE
    face = cq.Face.makeFromWires(_section(x0 - 10, w, zb, zt, nt, nb, ts))
    pocket = cq.Solid.extrudeLinear(face, V(100, 0, 0))
    airbox = _one(airbox.cut(pocket))
    face2 = cq.Face.makeFromWires(_section(x0 + 80, w, zb, zt, nt, nb, ts))
    intake = cq.Solid.extrudeLinear(face2, V(25, 0, 0))

    # Shark fin, 10 mm thick, top edge at z 950 with a teal capping band.
    top = [(2420, 935), (2560, 950), (3150, 950), (3220, 942), (3262, 922)]
    fin_pts = [(2330, 860)] + top + [(3360, 490)]
    fin = _prism_xz(fin_pts, -5, 5)
    cap_zone = _prism_xz(
        [(x, z + 60) for x, z in top] + [(x, z - 18) for x, z in reversed(top)], -20, 20
    )
    fin_cap = _one(fin.intersect(cap_zone))
    fin = _one(fin.cut(cap_zone))
    return [
        ("airbox", "body", "black", airbox),
        ("airbox_intake", "body", "graphite", intake),
        ("shark_fin", "body", "black", fin),
        ("shark_fin_edge", "body", "teal", fin_cap),
    ]


def _sidepod_parts():
    pod = _sidepod()
    x0, yi, yo, zb, zt, nt, nb, ts, un = SIDEPOD[0]
    inlet = _section(
        x0 - 20, yo - yi, zb, zt, nt, nb, ts, yc=0.5 * (yi + yo), under=un, grow=-INLET_INSET
    )
    pocket = cq.Solid.extrudeLinear(cq.Face.makeFromWires(inlet), V(20 + INLET_DEPTH, 0, 0))
    pod = _one(pod.cut(pocket))
    inlet_face = cq.Solid.extrudeLinear(
        cq.Face.makeFromWires(inlet.translate(V(20 + INLET_DEPTH - 10, 0, 0))), V(25, 0, 0)
    )

    stripe = _stripe(pod, SHOULDER_LINE, 1632, 3300, -15)
    above = _prism_xz(SHOULDER_LINE + [(3700, 1200), (1500, 1200)], -50, 1000)
    shoulder = _one(pod.intersect(above))
    pod = _one(pod.cut(above))

    parts = []
    for name, mat, solid in [
        ("sidepod", "black", pod),
        ("sidepod_shoulder", "silver", shoulder),
        ("sidepod_inlet", "graphite", inlet_face),
        ("teal_pinstripe_sidepod", "teal", stripe),
    ]:
        parts.append((name + "_right", "body", mat, solid))
        parts.append((name + "_left", "body", mat, _mirror(solid)))
    return parts


def _tail_parts():
    xs = [3450, 3575, 3700, 3825, 3960]
    tops = [440, 448, 450, 446, 440]
    gearbox = _loft(
        [
            _section(x, GEARBOX_W, roof_z(x) + DIFF_T - 10, zt, 4.0, 4.0, 0.92)
            for x, zt in zip(xs, tops)
        ]
    )
    light = _box(3945, 3968, -38, 38, 300, 348)

    # Exhaust exits between the rear-wing pylons (|y| >= 41), so keep r < 41.
    p0, p1 = V(3380, 0, 432), V(3840, 0, 478)
    axis = p1 - p0
    length, d = axis.Length, axis.normalized()
    exhaust = cq.Solid.makeCylinder(36, length, p0, d)
    bore = cq.Solid.makeCylinder(28, 70, p0 + d * (length - 60), d)
    exhaust = _one(exhaust.cut(bore))
    core = cq.Solid.makeCylinder(29, 15, p0 + d * (length - 65), d)
    return [
        ("gearbox", "body", "carbon", gearbox),
        ("rain_light", "body", "red", light),
        ("exhaust", "body", "silver", exhaust),
        ("exhaust_core", "body", "graphite", core),
    ]


def _cockpit_parts():
    hx, _hy, _hz = HELMET_C
    helmet = _ellipsoid(HELMET_C, HELMET_R)
    visor_shell = _ellipsoid(HELMET_C, tuple(r * 1.03 for r in HELMET_R))
    visor = _one(visor_shell.intersect(_box(hx - 200, hx - 45, -200, 200, 752, 812)))

    head_top = 700.0
    pad = _cockpit_prism(COCKPIT_FLOOR_Z + 10, head_top)
    pad = _one(pad.intersect(_box(1790, 2100, -300, 300, 0, 1000)))
    hole = cq.Face.makeFromWires(cq.Wire.makeEllipse(105, 88, V(hx, 0, 0), V(0, 0, 1), V(1, 0, 0)))
    hole = cq.Solid.extrudeLinear(hole, V(0, 0, 1000))
    headrest = _one(pad.cut(hole))
    try:
        top_edges = [e for e in headrest.Edges() if abs(e.Center().z - head_top) < 1e-3]
        rounded = headrest.fillet(15.0, top_edges)
        if rounded.isValid():
            headrest = _one(rounded)
    except (ValueError, RuntimeError, StdFail_NotDone):
        headrest = _one(pad.cut(hole))

    neck = cq.Face.makeFromWires(
        cq.Wire.makeEllipse(70, 62, V(hx + 15, 0, COCKPIT_FLOOR_Z + 10), V(0, 0, 1), V(1, 0, 0))
    )
    neck = cq.Solid.extrudeLinear(neck, V(0, 0, 690 - COCKPIT_FLOOR_Z - 10))
    torso = cq.Workplane().box(190, 380, 140).edges().fillet(40).val()
    torso = _one(torso.translate(V(1785, 0, COCKPIT_FLOOR_Z + 15 + 70)))

    # Halo: one swept hoop with two rear legs, plus the curved front pylon.
    half = [
        (2040, 210, 600),  # feet inside the monocoque, clear of the cockpit opening
        (2010, 300, 720),
        (1950, 305, 850),
        (1820, 285, 905),
        (1640, 215, 915),
        (1520, 110, 915),
    ]
    hoop_pts = [(x, -y, z) for x, y, z in half] + [(1475, 0, 912)] + list(reversed(half))
    halo = _tube(hoop_pts, 24.0)
    pylon = _tube([(1478, 0, 905), (1430, 0, 840), (1360, 0, 735), (1310, 0, 640)], 20.0)

    parts = [
        ("cockpit_headrest", "cockpit", "graphite", headrest),
        ("driver_torso", "cockpit", "graphite", torso),
        ("driver_neck", "cockpit", "graphite", neck),
        ("helmet", "cockpit", "white", helmet),
        ("helmet_visor", "cockpit", "glass", visor),
        ("halo_hoop", "cockpit", "black", halo),
        ("halo_front_pylon", "cockpit", "black", pylon),
    ]

    # Mirrors on short stalks rising from the sidepod tops.
    housing = cq.Workplane().box(76, 180, 80).edges().fillet(22).val()
    housing = _one(housing.translate(V(1640, 480, 745)))
    glass = cq.Workplane().box(10, 156, 58).edges("|X").fillet(14).val()
    glass = _one(glass.translate(V(1674, 480, 745)))
    stalk = _tube([(1690, 440, 615), (1672, 452, 680), (1650, 466, 725)], 13.0)
    for name, mat, solid in [
        ("mirror_housing", "black", housing),
        ("mirror_glass", "glass", glass),
        ("mirror_stalk", "black", stalk),
    ]:
        parts.append((name + "_right", "cockpit", mat, solid))
        parts.append((name + "_left", "cockpit", mat, _mirror(solid)))
    return parts


def _floor_parts():
    right = FLOOR_HALF
    left = [(x, -y) for x, y in reversed(right)]
    # left + right runs clockwise seen from above, so reverse it to get the
    # counter-clockwise order that _offset_polygon expects.
    bottom = list(reversed(left + right))
    n = len(bottom)
    dists = []
    for i in range(n):
        (x0, y0), (x1, y1) = bottom[i], bottom[(i + 1) % n]
        on_notch = (abs(x0 - DIFF_X0) < 1 and abs(x1 - DIFF_X0) < 1) or (
            abs(abs(y0) - DIFF_HALF_W) < 1 and abs(abs(y1) - DIFF_HALF_W) < 1
        )
        dists.append(0.0 if on_notch else FLOOR_TAPER)
    top = _offset_polygon(bottom, dists)
    w0 = cq.Wire.makePolygon([V(x, y, FLOOR_Z0) for x, y in bottom], close=True)
    w1 = cq.Wire.makePolygon([V(x, y, FLOOR_Z1) for x, y in top], close=True)
    floor = _one(cq.Solid.makeLoft([w0, w1], ruled=True))

    # Enclosed slots and small fins along the 2021-style diagonal cut.
    (ex, ey), (fx, fy) = FLOOR_HALF[3], FLOOR_HALF[4]
    el = math.hypot(fx - ex, fy - ey)
    ux, uy = (fx - ex) / el, (fy - ey) / el
    nx, ny = uy, -ux  # inboard normal of the right-hand diagonal edge
    slots = []
    for t in (0.12, 0.34, 0.56, 0.78):
        px, py = ex + t * (fx - ex), ey + t * (fy - ey)
        a = (px + 45 * nx, py + 45 * ny)
        b = (px + 145 * nx, py + 145 * ny)
        slot = _prism_xy(_band_planform([a, b], 12.0), FLOOR_Z0 - 5, FLOOR_Z1 + 5)
        slots += [slot, _mirror(slot)]
    for s in slots:
        floor = _one(floor.cut(s))

    parts = [
        ("floor", "floor", "carbon", floor),
        ("plank", "floor", "graphite", _box(700, 3100, -150, 150, PLANK_Z0, FLOOR_Z0 + 2)),
    ]

    underside = diffuser_underside()
    roof = underside + [(x, z + DIFF_T) for x, z in reversed(underside)]
    parts.append(("diffuser", "floor", "carbon", _prism_xz(roof, -DIFF_HALF_W, DIFF_HALF_W)))

    fence = [(DIFF_X0, FLOOR_Z0), (DIFF_X1, FLOOR_Z0)] + [
        (x, z + DIFF_T + 15) for x, z in reversed(underside)
    ]
    fence = _prism_xz(fence, DIFF_HALF_W - 6, DIFF_HALF_W + 6)
    side = [("diffuser_fence", fence)]

    sx = [3400 + 500 * i / 20 for i in range(21)]
    strake_prof = [(x, FLOOR_Z0 + 0.4 * (roof_z(x) - FLOOR_Z0)) for x in sx] + [
        (x, roof_z(x) + 8) for x in reversed(sx)
    ]
    for i, y in enumerate((180.0, 360.0), 1):
        side.append((f"diffuser_strake_{i}", _prism_xz(strake_prof, y - 4, y + 4)))

    for i, t in enumerate((0.2, 0.45, 0.7), 1):
        px, py = ex + t * (fx - ex) + 75 * nx, ey + t * (fy - ey) + 75 * ny
        center = [(px - 80, py - 6), (px, py), (px + 80, py + 6)]
        prof = [
            (px - 80, FLOOR_Z0 + 5),
            (px + 80, FLOOR_Z0 + 5),
            (px + 80, FLOOR_Z1 + 62),
            (px + 20, FLOOR_Z1 + 70),
            (px - 80, FLOOR_Z1 + 25),
        ]
        side.append((f"floor_fin_{i}", _vane(center, 8.0, prof)))

    for name, solid in side:
        parts.append((name + "_right", "floor", "carbon", solid))
        parts.append((name + "_left", "floor", "carbon", _mirror(solid)))
    return parts


def _vane_parts():
    side = []
    board = _vane(
        [(580, 646), (700, 650), (850, 660), (1000, 676), (1150, 698), (1300, 726)],
        10.0,
        [
            (580, FLOOR_Z0 + 2),
            (590, 300),
            (625, 372),
            (800, 388),
            (1050, 362),
            (1250, 322),
            (1300, 292),
            (1300, FLOOR_Z0 + 2),
        ],
    )
    side.append(("bargeboard", board))
    for i, y in enumerate((470.0, 530.0, 590.0), 1):
        top = 230 + 25 * i
        side.append(
            (
                f"bargeboard_vane_{i}",
                _vane(
                    [(640, y), (820, y + 10), (1000, y + 30)],
                    8.0,
                    [
                        (640, FLOOR_Z0 + 2),
                        (650, top - 30),
                        (690, top),
                        (1000, top - 40),
                        (1000, FLOOR_Z0 + 2),
                    ],
                ),
            )
        )
    side.append(
        (
            "sidepod_vane",
            _vane(
                [(1330, 668), (1450, 672), (1580, 678), (1700, 688)],
                10.0,
                [
                    (1330, FLOOR_Z0 + 2),
                    (1338, 430),
                    (1400, 540),
                    (1550, 570),
                    (1700, 585),
                    (1700, FLOOR_Z0 + 2),
                ],
            ),
        )
    )
    for i, y in enumerate((130.0, 185.0), 1):
        side.append(
            (
                f"chassis_vane_{i}",
                _vane(
                    [(80, y), (280, y + 8), (480, y + 22)],
                    8.0,
                    [(80, 300), (80, 165), (110, 148), (480, 112), (480, 300)],
                ),
            )
        )

    parts = []
    for name, solid in side:
        parts.append((name + "_right", "turning_vanes", "carbon", solid))
        parts.append((name + "_left", "turning_vanes", "carbon", _mirror(solid)))
    return parts


def build():
    """Return [(name, group, material, cadquery.Solid), ...] for the body."""
    return (
        _spine_parts()
        + _airbox_parts()
        + _sidepod_parts()
        + _tail_parts()
        + _cockpit_parts()
        + _floor_parts()
        + _vane_parts()
    )
