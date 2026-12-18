"""W12-inspired 2021 Formula One front and rear wings (CadQuery).

Original, non-proprietary geometry that is *inspired by* the 2021 regulation
era. It is not a reconstruction of any team's real surfaces.

Conventions
-----------
* Units are mm. X runs front to rear (freestream flows toward +x). Y is lateral
  (+y is the driver's right). Z is up, and the road is at z = 0.
* Front axle is at x = 0 and rear axle at x = 3700.
* Every part is an independent, closed, positive-volume ``cadquery.Shape``
  (a ``cq.Solid``). Parts that attach to each other overlap by a few mm, so
  nothing floats. Wing elements never touch each other.

Aerodynamic sections
--------------------
All wing elements come from one analytic family: a NACA 4-digit
thickness law with an exactly finite trailing edge, inverted camber (it bulges
toward the road, so the suction side faces down), and a rotation that puts the
trailing edge *above* the leading edge. The rear mainplane and flap are
prismatic: every y-station between the endplates, including y = 0, has
exactly the section returned by :func:`rear_profile`. The CAD spline is
interpolated through those same sample points.

Public API
----------
``build(flap_delta_deg=0.0)``       -> [(name, group, material, cq.Shape), ...]
``rear_wing(flap_delta_deg=0.0)``   -> rear-wing tuples only
``front_wing()``                    -> front-wing tuples only
``rear_profile(flap_delta_deg=0.0)``-> {"mainplane": [(x, z), ...], "flap": [...]}
``rear_slot_gap(flap_delta_deg=0.0)``-> minimum mainplane/flap distance (mm)

``flap_delta_deg`` is a positive rotation that raises the flap trailing edge
(more flap angle). The flap rotates about a fixed pivot at 10 %
of its chord, on the camber line.
"""

from __future__ import annotations

import math
from functools import lru_cache

import cadquery as cq
import numpy as np
from OCP.StdFail import StdFail_NotDone

V = cq.Vector

# Samples per surface. A closed section has 2 * _N - 1 points (upper TE ->
# LE -> lower TE). The trailing-edge closing segment is implicit.
_N = 81

# ----------------------------------------------------------------------------
# Analytic section family
# ----------------------------------------------------------------------------


def _camber(xi, m, p):
    """Return the NACA 4-digit mean line and its slope (unit chord)."""
    xi = np.asarray(xi, dtype=float)
    fwd = xi < p
    yc = np.where(
        fwd,
        m / p**2 * (2.0 * p * xi - xi**2),
        m / (1.0 - p) ** 2 * ((1.0 - 2.0 * p) + 2.0 * p * xi - xi**2),
    )
    dyc = np.where(fwd, 2.0 * m / p**2 * (p - xi), 2.0 * m / (1.0 - p) ** 2 * (p - xi))
    return yc, dyc


def _section_local(t, m, p, te_rel, n=_N):
    """Return a unit-chord inverted section of shape (2n-1, 2), ordered
    upper TE -> LE -> lower TE (counter-clockwise).

    The thickness law uses the closed-TE NACA coefficient (-0.1036) plus a
    linear ramp, so the trailing-edge thickness is exactly ``te_rel``. The
    camber is negated, which turns this into a downforce section.
    """
    beta = np.linspace(0.0, math.pi, n)
    xi = 0.5 * (1.0 - np.cos(beta))
    yt = (
        5.0
        * t
        * (0.2969 * np.sqrt(xi) - 0.1260 * xi - 0.3516 * xi**2 + 0.2843 * xi**3 - 0.1036 * xi**4)
        + 0.5 * te_rel * xi
    )
    yc, dyc = _camber(xi, m, p)
    yc, dyc = -yc, -dyc
    th = np.arctan(dyc)
    xu, zu = xi - yt * np.sin(th), yc + yt * np.cos(th)
    xl, zl = xi + yt * np.sin(th), yc - yt * np.cos(th)
    upper = np.column_stack([xu, zu])[::-1]
    lower = np.column_stack([xl, zl])[1:]
    return np.vstack([upper, lower])


def _rot(a_deg):
    a = math.radians(a_deg)
    return np.array([[math.cos(a), -math.sin(a)], [math.sin(a), math.cos(a)]])


def _place(local_pts, chord, x0, z0, alpha_deg):
    """Scale a unit-chord set of local points, rotate it so the TE rises by
    ``alpha_deg``, and put its LE at (x0, z0)."""
    return (np.asarray(local_pts) * chord) @ _rot(alpha_deg).T + np.array([x0, z0])


def _section(chord, t, m, p, te, x0, z0, alpha, tscale=1.0, n=_N):
    loc = _section_local(t * tscale, m, p, te / chord * tscale, n)
    return _place(loc, chord, x0, z0, alpha)


def _camber_point(xi, chord, m, p, x0, z0, alpha):
    yc, _ = _camber(np.array([xi]), m, p)
    return _place([[xi, -float(yc[0])]], chord, x0, z0, alpha)[0]


def _surface_point(xi, upper, chord, t, m, p, te, x0, z0, alpha, offset=0.0):
    """Return the analytic surface point at chord fraction xi on the upper or
    lower surface, offset along the local outward normal by ``offset`` mm."""
    xi = float(xi)
    yt = (
        5.0
        * t
        * (0.2969 * math.sqrt(xi) - 0.1260 * xi - 0.3516 * xi**2 + 0.2843 * xi**3 - 0.1036 * xi**4)
        + 0.5 * te / chord * xi
    )
    yc, dyc = _camber(np.array([xi]), m, p)
    yc, dyc = -float(yc[0]), -float(dyc[0])
    th = math.atan(dyc)
    sgn = 1.0 if upper else -1.0
    yt_mm = yt + offset / chord
    loc = [xi - sgn * yt_mm * math.sin(th), yc + sgn * yt_mm * math.cos(th)]
    return _place([loc], chord, x0, z0, alpha)[0]


# ----------------------------------------------------------------------------
# 2-D helpers
# ----------------------------------------------------------------------------


def _pt_seg_dist(P, A, B):
    """Return the min distance from each point in P (k,2) to the segments A->B (m,2)."""
    d = B - A
    L2 = np.maximum((d**2).sum(1), 1e-12)
    w = P[:, None, :] - A[None, :, :]
    tt = np.clip((w * d[None]).sum(2) / L2[None], 0.0, 1.0)
    proj = A[None] + tt[..., None] * d[None]
    return np.sqrt(((P[:, None, :] - proj) ** 2).sum(2)).min(1)


def _inside(P, poly):
    """Even-odd ray test for points P (k,2) against a closed polygon."""
    x, y = P[:, 0][:, None], P[:, 1][:, None]
    x1, y1 = poly[:, 0][None], poly[:, 1][None]
    x2, y2 = np.roll(poly[:, 0], -1)[None], np.roll(poly[:, 1], -1)[None]
    cond = (y1 > y) != (y2 > y)
    xin = x1 + (y - y1) * (x2 - x1) / np.where(y2 - y1 == 0, 1e-12, y2 - y1)
    return ((cond & (x < xin)).sum(1) % 2) == 1


def _poly_gap(a, b):
    """Return the signed minimum distance between closed polygons (negative if they overlap)."""
    a, b = np.asarray(a, float), np.asarray(b, float)
    if _inside(a, b).any() or _inside(b, a).any():
        return -1.0
    a2, b2 = np.roll(a, -1, 0), np.roll(b, -1, 0)
    return float(min(_pt_seg_dist(a, b, b2).min(), _pt_seg_dist(b, a, a2).min()))


def _hull(points):
    """Monotone-chain convex hull, counter-clockwise."""
    pts = sorted(set(map(tuple, np.round(np.asarray(points, float), 6))))
    if len(pts) < 3:
        return np.array(pts)

    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lo, hi = [], []
    for q in pts:
        while len(lo) >= 2 and cross(lo[-2], lo[-1], q) <= 0:
            lo.pop()
        lo.append(q)
    for q in reversed(pts):
        while len(hi) >= 2 and cross(hi[-2], hi[-1], q) <= 0:
            hi.pop()
        hi.append(q)
    return np.array(lo[:-1] + hi[:-1])


def _rounded_hull(groups, step=9.0):
    """Return a smooth closed outline: the convex hull of (points, radius)
    groups, each point inflated by its radius, resampled at ~``step`` mm."""
    ang = np.linspace(0.0, 2.0 * math.pi, 48, endpoint=False)
    circ = np.column_stack([np.cos(ang), np.sin(ang)])
    cloud = [np.asarray(p, float)[:, None, :] + r * circ[None] for p, r in groups]
    h = _hull(np.vstack([c.reshape(-1, 2) for c in cloud]))
    seg = np.roll(h, -1, 0) - h
    L = np.sqrt((seg**2).sum(1))
    s = np.concatenate([[0.0], np.cumsum(L)])
    n = max(24, int(s[-1] / step))
    tq = np.linspace(0.0, s[-1], n, endpoint=False)
    closed = np.vstack([h, h[:1]])
    out = np.column_stack([np.interp(tq, s, closed[:, 0]), np.interp(tq, s, closed[:, 1])])
    # Light Laplacian smoothing to turn hull corners into fair curves (the
    # inflation radius keeps everything still enclosed).
    for _ in range(3):
        out = 0.25 * np.roll(out, 1, 0) + 0.5 * out + 0.25 * np.roll(out, -1, 0)
    return out


# ----------------------------------------------------------------------------
# 3-D helpers
# ----------------------------------------------------------------------------


def _xz_wire(pts2d, y):
    """Return a closed wire in the plane y = const: one spline through all
    section samples, plus a straight trailing-edge segment."""
    vs = [V(float(x), float(y), float(z)) for x, z in pts2d]
    spl = cq.Edge.makeSpline(vs)
    te = cq.Edge.makeLine(vs[-1], vs[0])
    return cq.Wire.assembleEdges([spl, te])


def _xz_wire_periodic(pts2d, y):
    vs = [V(float(x), float(y), float(z)) for x, z in pts2d]
    return cq.Wire.assembleEdges([cq.Edge.makeSpline(vs, periodic=True)])


def _xz_wire_poly(pts2d, y):
    vs = [V(float(x), float(y), float(z)) for x, z in pts2d]
    return cq.Wire.makePolygon(vs + [vs[0]])


def _orient(solid):
    """Return the solid with outward-facing normals, so its volume is positive."""
    if solid.Volume() < 0:
        from OCP.BRepLib import BRepLib

        if not BRepLib.OrientClosedSolid_s(solid.wrapped):
            raise ValueError("Could not orient a closed solid")
    return solid


def _prism(wire, y0, y1):
    solid = cq.Solid.extrudeLinear(wire, [], V(0.0, float(y1 - y0), 0.0))
    return _orient(solid)


def _largest(shape):
    sols = shape.Solids() if hasattr(shape, "Solids") else [shape]
    if not sols:
        return shape
    return _orient(max(sols, key=lambda s: abs(s.Volume())))


def _fillet(solid, r):
    try:
        out = solid.fillet(r, solid.Edges())
        if out.isValid() and out.Volume() > 0:
            return _largest(out)
    except (ValueError, RuntimeError, StdFail_NotDone):
        return solid
    return solid


def _mirror_y(solid):
    return _orient(_largest(solid.mirror("XZ")))


def _wire_from_chains(chains, y):
    """Build a closed wire from consecutive point chains. A chain with more
    than two points becomes a spline; otherwise it becomes a line. Chains share
    their end points."""
    edges = []
    for ch in chains:
        vs = [V(float(x), float(y), float(z)) for x, z in ch]
        edges.append(cq.Edge.makeSpline(vs) if len(vs) > 2 else cq.Edge.makeLine(vs[0], vs[1]))
    return cq.Wire.assembleEdges(edges)


def _capped_plate(outline, y0, y1, band, fillet_r, inset=26.0):
    """Split a convex counter-clockwise outline plate into (body, top-edge cap) without booleans.

    The cap is a ``band``-mm vertical strip under the upper edge, between
    xmin + inset and xmax - inset. Body and cap share their spline seam
    exactly. Each piece is extruded and filleted on its own, which leaves a
    crisp panel line at the seam.
    """
    o = np.asarray(outline, float)
    o = np.roll(o, -int(np.argmax(o[:, 0])), 0)  # start at the rightmost point
    il = int(np.argmin(o[:, 0]))
    upper = o[: il + 1]  # right -> left over the top (CCW)
    rest = np.vstack([o[il:], o[:1]])  # left -> bottom -> right
    xa, xb = o[:, 0].min() + inset, o[:, 0].max() - inset
    ux, uz = upper[::-1, 0], upper[::-1, 1]  # x increasing

    def U(x):
        return float(np.interp(x, ux, uz))

    inner = upper[(upper[:, 0] < xb - 2.0) & (upper[:, 0] > xa + 2.0)]  # right -> left
    top = np.vstack([[xb, U(xb)], inner, [xa, U(xa)]])
    low = top - np.array([0.0, band])
    left_top = upper[upper[:, 0] < xa - 2.0]
    right_top = upper[upper[:, 0] > xb + 2.0]
    outer = np.vstack([[xa, U(xa)], left_top, rest[1:-1], right_top, [xb, U(xb)]])
    body_w = _wire_from_chains([outer, [outer[-1], low[0]], low, [low[-1], outer[0]]], y0)
    cap_w = _wire_from_chains([top, [top[-1], low[-1]], low[::-1], [low[0], top[0]]], y0)
    body = _fillet(_prism(body_w, y0, y1), fillet_r)
    cap = _fillet(_prism(cap_w, y0, y1), min(fillet_r, 2.0))
    return body, cap


def _ss(e0, e1, s):
    """Smoothstep with zero slope at both ends."""
    u = min(max((s - e0) / (e1 - e0), 0.0), 1.0)
    return u * u * (3.0 - 2.0 * u)


# ----------------------------------------------------------------------------
# REAR WING: analytic centre section (used verbatim for CAD and CFD)
# ----------------------------------------------------------------------------

REAR_SPAN = 1050.0  # outer face to outer face of the endplates
_RW_EP_T = 10.0  # endplate thickness
_RW_Y_IN = REAR_SPAN / 2.0 - _RW_EP_T  # endplate inner face (515)
_RW_EMBED = 2.0  # elements run 2 mm into each endplate

# Inverted, highly cambered mainplane (x ~ 3780 -> 4102).
RW_MAIN = {
    "chord": 330.0,
    "t": 0.118,
    "m": 0.078,
    "p": 0.42,
    "te": 2.6,
    "x0": 3780.0,
    "z0": 640.0,
    "alpha": 11.5,
}
# Flap: LE sits above and just ahead of the mainplane TE, and the TE reaches
# about x = 4250.
RW_FLAP = {
    "chord": 200.0,
    "t": 0.105,
    "m": 0.085,
    "p": 0.40,
    "te": 2.2,
    "x0": 4088.0,
    "z0": 726.0,
    "alpha": 36.0,
}
RW_FLAP_PIVOT_XI = 0.10  # flap pivot: 10 % chord, on the camber line


def _rw_main_pts():
    k = RW_MAIN
    return _section(k["chord"], k["t"], k["m"], k["p"], k["te"], k["x0"], k["z0"], k["alpha"])


def _rw_flap_pivot():
    k = RW_FLAP
    return _camber_point(RW_FLAP_PIVOT_XI, k["chord"], k["m"], k["p"], k["x0"], k["z0"], k["alpha"])


def _rw_flap_xform(pts, flap_delta_deg):
    """Rotate base-flap points about the pivot. A positive delta raises the TE."""
    piv = _rw_flap_pivot()
    return (np.asarray(pts, float) - piv) @ _rot(flap_delta_deg).T + piv


def _rw_flap_pts(flap_delta_deg=0.0):
    k = RW_FLAP
    base = _section(k["chord"], k["t"], k["m"], k["p"], k["te"], k["x0"], k["z0"], k["alpha"])
    return _rw_flap_xform(base, flap_delta_deg)


def rear_profile(flap_delta_deg=0.0):
    """Return the exact rear-wing centre section in absolute (x, z) mm.

    Each value is a closed section with no duplicated closing point, 161
    points, counter-clockwise: upper-surface TE -> LE -> lower-surface TE. The
    finite trailing edge is the implicit segment from the last point back to
    the first. The CAD solids are prismatic extrusions of splines through these
    exact points, so any y-station between the endplates (including y = 0)
    reproduces them.
    """
    d = float(flap_delta_deg)
    return {
        "mainplane": [(float(x), float(z)) for x, z in _rw_main_pts()],
        "flap": [(float(x), float(z)) for x, z in _rw_flap_pts(d)],
    }


def rear_slot_gap(flap_delta_deg=0.0):
    """Return the minimum mainplane-to-flap distance in mm (negative if they overlap)."""
    return _poly_gap(_rw_main_pts(), _rw_flap_pts(float(flap_delta_deg)))


# ----------------------------------------------------------------------------
# REAR WING: CAD
# ----------------------------------------------------------------------------


def _rw_interp_surface(upper, x):
    pts = _rw_main_pts()
    n = _N
    s = pts[:n][::-1] if upper else pts[n - 1 :]  # both run LE -> TE
    return float(np.interp(x, s[:, 0], s[:, 1]))


def _rw_endplate_outline(flap_delta_deg):
    groups = [(_rw_main_pts(), 13.0)]
    for d in sorted({0.0, 2.0, float(flap_delta_deg)}):
        groups.append((_rw_flap_pts(d), 13.0))
    groups += [
        ([(3806.0, 836.0)], 14.0),  # squared-off, rounded top-front corner
        ([(3995.0, 476.0)], 22.0),  # swept lower leading edge
        ([(4222.0, 452.0)], 24.0),  # lower trailing foot
        ([(4258.0, 600.0)], 12.0),
    ]
    return _rounded_hull(groups, step=8.0)


def _rw_pylon_outline(x_top0=3878.0, x_top1=4032.0):
    """Return the pylon side profile: tail top (z ~ 185) to the mainplane underside."""
    xs = np.linspace(x_top0, x_top1, 18)
    top = [(x, _rw_interp_surface(False, x) + 5.0) for x in xs]  # 5 mm embed
    # Trailing edge sweeps aft as it climbs; leading edge is gently curved.
    te = [(4020.0, 560.0), (3975.0, 400.0), (3925.0, 270.0), (3896.0, 185.0)]
    base = [(3850.0, 185.0)]
    le = [(3792.0, 185.0), (3800.0, 300.0), (3826.0, 430.0), (3856.0, 545.0)]
    return np.array(top + te + base + le)


def _rw_drs(flap_delta_deg):
    """Return the DRS actuator pod (with a red nose cap), rod and flap clevis."""
    parts = []
    main = _rw_main_pts()
    up = main[:_N][::-1]  # upper surface LE -> TE

    def surf(x):
        z = float(np.interp(x, up[:, 0], up[:, 1]))
        dz = float(np.interp(x + 1.0, up[:, 0], up[:, 1]) - np.interp(x - 1.0, up[:, 0], up[:, 1]))
        t = np.array([2.0, dz])
        t /= np.linalg.norm(t)
        return np.array([x, z]), t

    xa, xb = 3912.0, 4056.0
    W, H = 19.0, 22.0  # max half-width / half-height (mm)

    def ellipse(u):
        x = xa + u * (xb - xa)
        p, t = surf(x)
        n = np.array([-t[1], t[0]])
        r = (u**0.5) * (1.0 - u) ** 0.85 / (0.37**0.5 * 0.63**0.85)
        w, h = max(W * r, 0.6), max(H * r, 0.6)
        c = p + n * (h * 0.72 - 3.0)
        return (
            cq.Wire.makeEllipse(w, h, V(c[0], 0.0, c[1]), V(t[0], 0.0, t[1]), V(0.0, 1.0, 0.0)),
            c,
            n,
            h,
        )

    us_nose = [0.015, 0.05, 0.1]
    us_body = [0.1, 0.2, 0.35, 0.5, 0.65, 0.8, 0.92]
    nose = _orient(cq.Solid.makeLoft([ellipse(u)[0] for u in us_nose]))
    body = _orient(cq.Solid.makeLoft([ellipse(u)[0] for u in us_body]))
    parts.append(("rear_drs_pod", "rear_wing", "black", body))
    parts.append(("rear_drs_pod_nose", "rear_wing", "red", nose))

    # Flap clevis: a thin fin on the flap pressure (upper) side, at 13-42 % chord.
    k = RW_FLAP
    args = (k["chord"], k["t"], k["m"], k["p"], k["te"], k["x0"], k["z0"], k["alpha"])
    base = [_surface_point(xi, True, *args, offset=-2.5) for xi in np.linspace(0.42, 0.13, 8)]
    apex_lo = _surface_point(0.20, True, *args, offset=24.0)
    apex_hi = _surface_point(0.28, True, *args, offset=27.0)
    apex_tr = _surface_point(0.36, True, *args, offset=18.0)
    fin = np.array([apex_lo, apex_hi, apex_tr] + base[:1] + base[1:])
    fin = _rw_flap_xform(fin, flap_delta_deg)
    clevis = _prism(_xz_wire_poly(fin, -4.0), -4.0, 4.0)
    parts.append(("rear_drs_clevis", "rear_wing", "silver", clevis))

    # Actuator rod: from inside the pod's tail to inside the clevis apex.
    _, cA, nA, hA = ellipse(0.82)
    A = cA + nA * 0.3 * hA
    B = _rw_flap_xform([_surface_point(0.27, True, *args, offset=19.0)], flap_delta_deg)[0]
    vec = B - A
    L = float(np.linalg.norm(vec))
    rod = _orient(cq.Solid.makeCylinder(3.2, L, V(A[0], 0.0, A[1]), V(vec[0] / L, 0.0, vec[1] / L)))
    parts.append(("rear_drs_rod", "rear_wing", "silver", rod))
    return parts


def rear_elements(flap_delta_deg=0.0):
    """The same two lifting solids for the finite-span simulation and the assembly."""
    y0, y1 = -(_RW_Y_IN + _RW_EMBED), _RW_Y_IN + _RW_EMBED
    return tuple(_prism(_xz_wire(pts, y0), y0, y1) for pts in rear_profile(flap_delta_deg).values())


@lru_cache(maxsize=8)
def _rear_wing_cached(flap_delta_deg):
    d = float(flap_delta_deg)
    out = []
    main, flap = rear_elements(d)
    out.append(("rear_mainplane", "rear_wing", "carbon", main))
    out.append(("rear_flap", "rear_wing", "black", flap))

    # Sculpted endplates with a teal top-edge cap.
    body, cap = _capped_plate(_rw_endplate_outline(d), _RW_Y_IN, REAR_SPAN / 2.0, 15.0, 3.2)
    out.append(("rear_endplate_r", "rear_wing", "carbon", body))
    out.append(("rear_endplate_cap_r", "rear_wing", "teal", cap))
    out.append(("rear_endplate_l", "rear_wing", "carbon", _mirror_y(body)))
    out.append(("rear_endplate_cap_l", "rear_wing", "teal", _mirror_y(cap)))

    # Twin pylons: from the tail top (x <= 3900, |y| <= 85, z ~ 200) up to
    # the mainplane underside.
    py_w = _xz_wire_poly(_rw_pylon_outline(), 41.0)
    # Keep these thin, segmented support profiles sharp: rolling a fillet
    # across the almost-tangent segments changes face areas on STEP import.
    pylon = _prism(py_w, 41.0, 55.0)
    out.append(("rear_pylon_r", "rear_wing", "carbon", pylon))
    out.append(("rear_pylon_l", "rear_wing", "carbon", _mirror_y(pylon)))

    out += _rw_drs(d)
    return tuple(out)


def rear_wing(flap_delta_deg=0.0):
    """Return the rear-wing parts as (name, group, material, cq.Shape) tuples."""
    return list(_rear_wing_cached(round(float(flap_delta_deg), 6)))


# ----------------------------------------------------------------------------
# FRONT WING
# ----------------------------------------------------------------------------

FRONT_SPAN = 2000.0
_FW_EP_T = 10.0
_FW_Y_IN = FRONT_SPAN / 2.0 - _FW_EP_T  # 990: endplate inner face
_FW_Y_TIP = _FW_Y_IN + 3.0  # elements run 3 mm into the endplate
_FW_Y_NEUTRAL = 250.0  # mainplane-only centre section, |y| <= 250
_FW_Y_FLAP = 262.0  # inboard end of the flap stack
_FW_Z0 = 101.0  # centre mainplane LE height

# Flaps 1..4: chord, t, m, p, te, d_alpha (inboard), overlap, slot gap.
_FW_FLAPS = [
    (150.0, 0.095, 0.060, 0.40, 1.8, 4.5, 12.0, 7.5),
    (130.0, 0.095, 0.065, 0.40, 1.6, 9.5, 11.0, 7.0),
    (114.0, 0.100, 0.070, 0.40, 1.5, 15.0, 10.0, 6.5),
    (100.0, 0.100, 0.075, 0.40, 1.4, 21.0, 9.0, 6.0),
]
_FW_STATIONS = [
    262.0,
    276.0,
    300.0,
    350.0,
    430.0,
    530.0,
    640.0,
    750.0,
    850.0,
    920.0,
    962.0,
    _FW_Y_TIP,
]


def _fw_s(y):
    return min(max((abs(y) - _FW_Y_NEUTRAL) / (_FW_Y_TIP - _FW_Y_NEUTRAL), 0.0), 1.0)


def _fw_main_args(y):
    s = _fw_s(y)
    chord = 372.0 - 14.0 * _ss(0.0, 0.25, s)
    x0 = -1220.0 + 14.0 * s * s
    z0 = _FW_Z0 + 9.0 * _ss(0.0, 0.45, s) + 6.0 * _ss(0.7, 1.0, s)  # tip curls up
    alpha = 2.4 + 0.8 * _ss(0.0, 0.3, s) - 1.2 * _ss(0.55, 1.0, s)
    m = 0.050 + 0.008 * _ss(0.0, 0.3, s)
    return (chord, 0.088, m, 0.45, 2.0, x0, z0, alpha)


def _fw_load(s):
    """Return the spanwise flap-angle factor: fully loaded inboard, depowered toward the tip."""
    return 1.0 - 0.30 * _ss(0.15, 0.85, s) - 0.16 * _ss(0.82, 1.0, s)


def _fw_place_flap(prev_pts, chord, t, m, p, te, alpha, overlap, gap, tscale=1.0):
    """Set the flap LE height so the minimum slot distance equals ``gap``."""
    upper_te = prev_pts[0]
    x0 = upper_te[0] - overlap
    a_loc = prev_pts[prev_pts[:, 0] > x0 - 45.0]  # slot region of the previous element
    a2 = np.roll(prev_pts, -1, 0)
    lo, hi = upper_te[1] - 30.0, upper_te[1] + 80.0
    for _ in range(26):
        mid = 0.5 * (lo + hi)
        fl = _section(chord, t, m, p, te, x0, mid, alpha, tscale, n=41)
        b_loc = fl[fl[:, 0] < upper_te[0] + 45.0]
        if _inside(b_loc, prev_pts).any() or _inside(a_loc, fl).any():
            g = -1.0
        else:
            g = min(
                _pt_seg_dist(b_loc, prev_pts, a2).min(),
                _pt_seg_dist(a_loc, fl, np.roll(fl, -1, 0)).min(),
            )
        if g < gap:
            lo = mid
        else:
            hi = mid
    return x0, hi


@lru_cache(maxsize=64)
def _fw_station(y):
    """Return [(args, pts), ...] for the mainplane and every flap at |y|."""
    margs = _fw_main_args(y)
    out = [(margs, _section(*margs))]
    if y < _FW_Y_FLAP - 1e-6:
        return tuple(out)
    s = _fw_s(y)
    alpha_main = margs[7]
    prev = out[0][1]
    for c, t, m, p, te, da, ov, gap in _FW_FLAPS:
        chord = c * (1.0 - 0.05 * s)
        alpha = alpha_main + da * _fw_load(s)
        x0, z0 = _fw_place_flap(prev, chord, t, m, p, te, alpha, ov, gap)
        args = (chord, t, m, p, te, x0, z0, alpha)
        pts = _section(*args)
        out.append((args, pts))
        prev = pts
    return tuple(out)


def _fw_loft(index, stations):
    wires = [_xz_wire(_fw_station(y)[index][1], y) for y in stations]
    return _orient(cq.Solid.makeLoft(wires, ruled=False))


def _fw_mainplane():
    centre = _prism(
        _xz_wire(_section(*_fw_main_args(0.0)), -_FW_Y_NEUTRAL), -_FW_Y_NEUTRAL, _FW_Y_NEUTRAL
    )
    right = _fw_loft(0, [_FW_Y_NEUTRAL] + _FW_STATIONS)
    left = _mirror_y(right)
    try:
        fused = centre.fuse(right, left).clean()
        sol = fused.Solids()
        if len(sol) == 1 and sol[0].isValid():
            return [("fw_mainplane", "front_wing", "carbon", _orient(sol[0]))]
    except (ValueError, RuntimeError, StdFail_NotDone):
        # Keep all three separate solids if the kernel cannot sew the seam.
        return [
            (
                "fw_mainplane",
                "front_wing",
                "carbon",
                cq.Compound.makeCompound([centre, right, left]),
            )
        ]
    return [
        ("fw_mainplane", "front_wing", "carbon", centre),
        ("fw_mainplane_outer_r", "front_wing", "carbon", right),
        ("fw_mainplane_outer_l", "front_wing", "carbon", left),
    ]


def _fw_endplate_outline():
    tip = _fw_station(_FW_Y_TIP)
    groups = [(pts, 9.0) for _, pts in tip]
    top_te = tip[-1][1][0]
    groups += [
        ([(-1203.0, 84.0)], 12.0),  # rounded toe
        ([(-1150.0, 182.0)], 14.0),  # raised front shoulder
        ([(top_te[0] - 60.0, top_te[1] + 6.0)], 16.0),
        ([(-470.0, 92.0)], 18.0),  # rear foot
        ([(-900.0, 80.0)], 8.0),
    ]
    return _rounded_hull(groups, step=8.0)


def _fw_pylon_outline():
    margs = _fw_main_args(0.0)
    pts = _section(*margs)
    up = pts[:_N][::-1]  # upper surface LE -> TE
    xs = np.linspace(-1046.0, -878.0, 16)
    bottom = [(x, float(np.interp(x, up[:, 0], up[:, 1])) - 4.0) for x in xs]
    top = [(-912.0, 270.0), (-935.0, 270.0), (-990.0, 270.0), (-1012.0, 270.0)]
    le = [(-1030.0, 200.0), (-1042.0, 140.0)]
    te = [(-886.0, 160.0), (-898.0, 220.0)]
    return np.array(bottom + te + top + le)


def _fw_strake(y, thick=4.0):
    margs, pts = _fw_station(y)[0]
    lo = pts[_N - 1 :]  # lower surface LE -> TE
    chord, x0 = margs[0], margs[5]
    xa, xb = x0 + 0.10 * chord, x0 + 0.66 * chord
    xs = np.linspace(xa, xb, 14)
    top = [(x, float(np.interp(x, lo[:, 0], lo[:, 1])) + 3.0) for x in xs]
    zmin = min(z for _, z in top) - 3.0
    zb = max(72.0, zmin - 13.0)
    bot = [(xb - 30.0, zb + 6.0), (xb - 120.0, zb + 1.0), (xa + 30.0, zb)]
    poly = np.array(top + bot)
    return _prism(_xz_wire_poly(poly, y - thick / 2.0), y - thick / 2.0, y + thick / 2.0)


def _fw_stay(y, thick=3.0):
    """Return a silver flap stay: a thin bracket that ties all five elements together near their TEs."""
    st = _fw_station(y)
    chain = []
    for args, _ in st:
        chord, _t, m, p, _te, x0, z0, alpha = args[:8]
        chain.append(_camber_point(0.86, chord, m, p, x0, z0, alpha))
    chain = np.array(chain)
    tang = np.gradient(chain, axis=0)
    tang /= np.linalg.norm(tang, axis=1)[:, None]
    nrm = np.column_stack([-tang[:, 1], tang[:, 0]])
    poly = np.vstack([chain + 5.0 * nrm, (chain - 5.0 * nrm)[::-1]])
    return _prism(_xz_wire_poly(poly, y - thick / 2.0), y - thick / 2.0, y + thick / 2.0)


@lru_cache(maxsize=1)
def _front_wing_cached():
    out = []
    out += _fw_mainplane()

    mats = ["black", "carbon", "black", "carbon"]
    for k in range(1, 5):
        r = _fw_loft(k, _FW_STATIONS)
        out.append((f"fw_flap{k}_r", "front_wing", mats[k - 1], r))
        out.append((f"fw_flap{k}_l", "front_wing", mats[k - 1], _mirror_y(r)))

    body, cap = _capped_plate(_fw_endplate_outline(), _FW_Y_IN, FRONT_SPAN / 2.0, 13.0, 3.0)
    out.append(("fw_endplate_r", "front_wing", "carbon", body))
    out.append(("fw_endplate_cap_r", "front_wing", "teal", cap))
    out.append(("fw_endplate_l", "front_wing", "carbon", _mirror_y(body)))
    out.append(("fw_endplate_cap_l", "front_wing", "teal", _mirror_y(cap)))

    pyl = _prism(_xz_wire_poly(_fw_pylon_outline(), 58.0), 58.0, 72.0)
    out.append(("fw_pylon_r", "front_wing", "black", pyl))
    out.append(("fw_pylon_l", "front_wing", "black", _mirror_y(pyl)))

    for i, ys in enumerate((850.0, 920.0)):
        sk = _fw_strake(ys)
        out.append((f"fw_strake{i + 1}_r", "front_wing", "graphite", sk))
        out.append((f"fw_strake{i + 1}_l", "front_wing", "graphite", _mirror_y(sk)))

    stay = _fw_stay(640.0)
    out.append(("fw_flap_stay_r", "front_wing", "silver", stay))
    out.append(("fw_flap_stay_l", "front_wing", "silver", _mirror_y(stay)))
    return tuple(out)


def front_wing():
    """Return the front-wing parts as (name, group, material, cq.Shape) tuples."""
    return list(_front_wing_cached())


def build(flap_delta_deg=0.0):
    """Return every wing part as (unique_name, group, material, cq.Shape) tuples."""
    return front_wing() + rear_wing(flap_delta_deg)


__all__ = ["build", "front_wing", "rear_elements", "rear_profile", "rear_slot_gap", "rear_wing"]
