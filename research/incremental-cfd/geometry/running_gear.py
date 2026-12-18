"""Running gear for the 2021-spec F1 research car (W12-era proportions).

Builds the tyres, 13-inch open rims, brakes, uprights and suspension links for
all four corners as CadQuery solids. Bodywork, wings, export and viewing are
handled by other modules.

Frame (shared by every geometry module, all units mm):
    X  front -> rear; front axle at x=0, rear axle at x=3700
    Y  lateral; +Y is the driver's right
    Z  up; the road plane is z=0 and the tyres touch it

Wheel-frame helpers use ``r`` (radius from the axle), ``theta`` (degrees from
+X, rearward, toward +Z) and ``a`` (axial distance from the tyre mid-plane,
positive outboard). The same numbers describe the left and right corners.

Inboard pickups sit 45-120 mm inside the monocoque and gearbox envelopes from
the brief (monocoque 420 wide at x=0 centred z=400, 550 wide at x=700; gearbox
x 3500-3960, 170 wide, centred z~240). Once assembled, every link overlaps the
structure it mounts to. Outboard ends are buried in the upright or in a
ball-joint node, so no part floats.

Public API:
    build() -> list[Part]      Part is a (name, group, material, shape) tuple
    validate(parts) -> dict    raises ValueError on bad output, returns a summary
"""

from __future__ import annotations

import math
import re
from collections.abc import Sequence
from dataclasses import dataclass
from typing import NamedTuple

import cadquery as cq

Vec = cq.Vector
FORWARD_AXIS = Vec(1, 0, 0)
Pt2 = tuple[float, float]
Pt3 = tuple[float, float, float]

GROUPS = ("wheels", "brakes", "suspension")
MATERIALS = ("graphite", "carbon", "black", "rubber", "silver", "teal", "red", "white", "gold")


class Part(NamedTuple):
    name: str
    group: str
    material: str
    shape: cq.Shape


# --------------------------------------------------------------------------
# Shared wheel dimensions (radial values in mm from the axle)
# --------------------------------------------------------------------------
WHEEL_Z = 335.0  # axle height; 670 mm tyres touch the road at z=0
TYRE_RADIUS = 335.0
TYRE_BEAD_R = 163.0  # tyre inner radius, seated 2 mm into the bead seat
TYRE_BEAD_TOP_R = 185.0  # sidewall leaves the rim flange here
SIDEWALL_MAX_R = 255.0  # radius of maximum section width
TYRE_SHOULDER = 52.0  # axial run of the rounded shoulder
STRIPE_BANDS = ((268.0, 273.0), (279.0, 284.0))  # paired sidewall pinstripes
STRIPE_PROUD = 1.0  # stripe stands proud of the sidewall
STRIPE_EMBED = 1.5  # and is sunk into it so the two overlap

RIM_SEAT_R = 165.0  # 13 inch bead seat
RIM_INNER_R = 156.0  # barrel bore
RIM_FLANGE_R = 184.0
RIM_FLANGE_T = 12.0
SPOKE_COUNT = 10

DISC_A = -20.0  # disc mid-plane (axial)
DISC_T = 32.0  # 2021 maximum thickness
DISC_INNER_R = 88.0
CALIPER_THETA = -15.0  # trailing, slightly low
CALIPER_SPAN = 70.0
CALIPER_R = (106.0, 151.0)
CALIPER_A = (-62.0, 22.0)
DRUM_R = (141.0, 150.0)
DRUM_A = (-74.0, -40.0)
WISHBONE_SECTION = (19.0, 8.0)  # semi-chord, semi-thickness; below node radius 21


@dataclass(frozen=True)
class AxleSpec:
    name: str
    x: float  # axle station
    half_track: float  # |y| of tyre mid-plane
    tyre_width: float
    rim_half_width: float  # flange inner face (bead seat half width)
    hub_face: float  # inboard face of the rim centre ring
    disc_radius: float
    upright_x: tuple[float, float]  # upright body fore/aft extent (wheel frame)
    upright_a: tuple[float, float]  # upright body axial extent
    bearing_a: tuple[float, float]
    bearing_r: float
    hub_inboard_a: float
    duct_a_inboard: float  # brake-duct inlet mouth, inboard of the tyre
    high_upper_arm: bool  # upright extension carries a high upper ball joint
    rod_name: str  # "pushrod" or "pullrod"
    steer_name: str  # "track_rod" or "toe_link"


@dataclass(frozen=True)
class HardPoints:
    """Suspension geometry for the right-hand (+Y) corner.

    Outboard points are wheel-frame (dx, a, dz) offsets from the wheel centre.
    Inboard points are absolute (x, |y|, z), mirrored for the left corner.
    """

    lower_ball: Pt3
    upper_ball: Pt3
    lower_inboard: tuple[Pt3, Pt3]  # (front leg, rear leg)
    upper_inboard: tuple[Pt3, Pt3]
    rod_out: Pt3
    rod_in: Pt3
    steer_out: Pt3
    steer_in: Pt3
    lower_node_r: float
    upper_node_r: float
    shaft_in: Pt3 | None = None
    shaft_out: Pt3 | None = None


FRONT = AxleSpec(
    name="front",
    x=0.0,
    half_track=845.0,
    tyre_width=305.0,
    rim_half_width=128.0,
    hub_face=55.0,
    disc_radius=139.0,
    upright_x=(-42.0, 42.0),
    upright_a=(-112.0, -62.0),
    bearing_a=(-120.0, -55.0),
    bearing_r=68.0,
    hub_inboard_a=-125.0,
    duct_a_inboard=-230.0,
    high_upper_arm=True,
    rod_name="pushrod",
    steer_name="track_rod",
)
REAR = AxleSpec(
    name="rear",
    x=3700.0,
    half_track=795.0,
    tyre_width=405.0,
    rim_half_width=172.0,
    hub_face=95.0,
    disc_radius=133.0,
    upright_x=(-48.0, 52.0),
    upright_a=(-120.0, -70.0),
    bearing_a=(-128.0, -62.0),
    bearing_r=70.0,
    hub_inboard_a=-130.0,
    duct_a_inboard=-280.0,
    high_upper_arm=False,
    rod_name="pullrod",
    steer_name="toe_link",
)

FRONT_POINTS = HardPoints(
    lower_ball=(0.0, -95.0, -125.0),
    upper_ball=(0.0, -182.0, 255.0),  # high upper wishbone, inboard of the tyre
    lower_inboard=((-170.0, 120.0, 300.0), (280.0, 130.0, 290.0)),
    upper_inboard=((-150.0, 120.0, 490.0), (250.0, 130.0, 500.0)),
    rod_out=(10.0, -105.0, -117.0),  # pushrod on the lower ball-joint node
    rod_in=(120.0, 110.0, 510.0),  # rocker inside the monocoque
    steer_out=(-100.0, -182.0, 210.0),  # track rod tucked under the upper wishbone
    steer_in=(-190.0, 120.0, 470.0),
    lower_node_r=21.0,
    upper_node_r=21.0,
)
REAR_POINTS = HardPoints(
    lower_ball=(0.0, -95.0, -127.0),
    upper_ball=(0.0, -95.0, 127.0),
    lower_inboard=((3540.0, 45.0, 195.0), (3900.0, 45.0, 235.0)),
    upper_inboard=((3560.0, 45.0, 300.0), (3880.0, 45.0, 310.0)),
    rod_out=(42.0, -105.0, 97.0),  # pullrod from the upright top
    rod_in=(3790.0, 40.0, 200.0),  # clear the diffuser roof below the gearbox
    steer_out=(115.0, -95.0, -35.0),
    steer_in=(3900.0, 45.0, 255.0),
    lower_node_r=21.0,
    upper_node_r=21.0,
    shaft_in=(3700.0, 62.0, 248.0),  # differential output
    shaft_out=(0.0, -117.0, 0.0),  # into the hub
)

AXLES: tuple[tuple[AxleSpec, HardPoints], ...] = ((FRONT, FRONT_POINTS), (REAR, REAR_POINTS))


# --------------------------------------------------------------------------
# Generic solid helpers
# --------------------------------------------------------------------------
def _fuse(shapes: Sequence[cq.Shape]) -> cq.Shape:
    """Boolean union; returns a single Solid when the pieces are connected."""
    base = shapes[0]
    if len(shapes) > 1:
        base = base.fuse(*shapes[1:]).clean()
    solids = base.Solids()
    return solids[0] if len(solids) == 1 else base


def _compound(shapes: Sequence[cq.Shape]) -> cq.Compound:
    return cq.Compound.makeCompound(list(shapes))


def _sphere(centre: Vec, radius: float) -> cq.Solid:
    return cq.Solid.makeSphere(radius, centre, angleDegrees1=-90, angleDegrees2=90)


def _cyl(p0: Vec, p1: Vec, radius: float) -> cq.Solid:
    d = p1 - p0
    return cq.Solid.makeCylinder(radius, d.Length, p0, d.normalized())


def _section_axes(p0: Vec, p1: Vec, major_dir: Vec) -> tuple[Vec, Vec]:
    """Link direction and the major_dir projected normal to it."""
    n = (p1 - p0).normalized()
    m = major_dir - n * major_dir.dot(n)
    if m.Length < 1e-6:
        m = Vec(0, 0, 1) - n * n.z
    return n, m.normalized()


def _strut(p0: Vec, p1: Vec, sec0: Pt2, sec1: Pt2, major_dir: Vec = FORWARD_AXIS) -> cq.Solid:
    """Tapered elliptical link from p0 to p1.

    Sections are (semi-major, semi-minor). The major axis follows ``major_dir``
    projected normal to the link, so by default the link is streamlined into
    the +X airflow.
    """
    n, m = _section_axes(p0, p1, major_dir)
    w0 = cq.Wire.makeEllipse(sec0[0], sec0[1], p0, n, m)
    w1 = cq.Wire.makeEllipse(sec1[0], sec1[1], p1, n, m)
    return cq.Solid.makeLoft([w0, w1], ruled=True)


def _prism(p0: Vec, p1: Vec, sec: Pt2, major_dir: Vec = FORWARD_AXIS) -> cq.Solid:
    """Constant elliptical link. Booleans on it run ~3x faster than on a loft."""
    n, m = _section_axes(p0, p1, major_dir)
    face = cq.Face.makeFromWires(cq.Wire.makeEllipse(sec[0], sec[1], p0, n, m))
    return cq.Solid.extrudeLinear(face, p1 - p0)


def _bezier(ctrl: Sequence[Pt2], t: float) -> Pt2:
    (x0, y0), (x1, y1), (x2, y2), (x3, y3) = ctrl
    u = 1.0 - t
    b0, b1, b2, b3 = u**3, 3 * u * u * t, 3 * u * t * t, t**3
    return (b0 * x0 + b1 * x1 + b2 * x2 + b3 * x3, b0 * y0 + b1 * y1 + b2 * y2 + b3 * y3)


# --------------------------------------------------------------------------
# Corner frame
# --------------------------------------------------------------------------
class _Corner:
    def __init__(self, axle: AxleSpec, hp: HardPoints, side: int):
        self.axle, self.hp, self.side = axle, hp, side
        self.centre = Vec(axle.x, side * axle.half_track, WHEEL_Z)
        self.axis = Vec(0, side, 0)
        self.prefix = f"{axle.name}_{'right' if side > 0 else 'left'}"

    # points ---------------------------------------------------------------
    def g(self, dx: float, a: float, dz: float) -> Vec:
        """Wheel frame (fore/aft, axial-outboard, up) to global."""
        return self.centre + Vec(dx, self.side * a, dz)

    def p(self, r: float, theta: float, a: float) -> Vec:
        t = math.radians(theta)
        return self.g(r * math.cos(t), a, r * math.sin(t))

    def w(self, pt: Pt3) -> Vec:
        return self.g(*pt)

    def inboard(self, pt: Pt3) -> Vec:
        return Vec(pt[0], self.side * pt[1], pt[2])

    # solids ---------------------------------------------------------------
    def _wire(self, start: Pt2, segments: Sequence) -> cq.Wire:
        """Closed (r, a) profile in the wheel's z=centre plane at theta=0.

        Each segment is either an end point (straight line) or a
        (control1, control2, end) cubic Bezier.
        """

        def to3(q: Pt2) -> Vec:
            return self.g(q[0], q[1], 0.0)

        edges, cur = [], start
        for seg in segments:
            if isinstance(seg[0], (int, float)):
                edges.append(cq.Edge.makeLine(to3(cur), to3(seg)))
                cur = seg
            else:
                c1, c2, end = seg
                edges.append(cq.Edge.makeBezier([to3(cur), to3(c1), to3(c2), to3(end)]))
                cur = end
        if math.dist(cur, start) > 1e-9:
            edges.append(cq.Edge.makeLine(to3(cur), to3(start)))
        return cq.Wire.assembleEdges(edges)

    def revolve(self, start: Pt2, segments: Sequence, angle: float = 360.0) -> cq.Solid:
        wire = self._wire(start, segments)
        return cq.Solid.revolve(wire, [], angle, self.centre, self.centre + Vec(0, 1, 0))

    def ring(self, pts: Sequence[Pt2]) -> cq.Solid:
        return self.revolve(pts[0], list(pts[1:]))

    def sector(self, pts: Sequence[Pt2], theta_c: float, span: float) -> cq.Solid:
        """Revolve a profile through ``span`` degrees centred on ``theta_c``."""
        solid = self.revolve(pts[0], list(pts[1:]), span)  # covers theta [-span, 0]
        return solid.rotate(self.centre, self.centre + Vec(0, 1, 0), -(theta_c + span / 2))

    def box(self, dx: Pt2, a: Pt2, dz: Pt2, fillet: float = 0.0) -> cq.Solid:
        """Box in the wheel frame; edges along the axle are optionally rounded."""
        lo, hi = self.g(dx[0], a[0], dz[0]), self.g(dx[1], a[1], dz[1])
        size = Vec(abs(hi.x - lo.x), abs(hi.y - lo.y), abs(hi.z - lo.z))
        wp = cq.Workplane("XY").box(size.x, size.y, size.z)
        if fillet > 0:
            wp = wp.edges("|Y").fillet(fillet)
        return wp.val().translate((lo + hi) * 0.5)


# --------------------------------------------------------------------------
# Wheels
# --------------------------------------------------------------------------
def _tyre_curves(axle: AxleSpec) -> tuple[list[Pt2], list[Pt2]]:
    """Outboard sidewall as two cubic Beziers from the bead to the tread edge.

    Both segments increase monotonically in r, which ``_axial_at`` relies on.
    """
    hw, b, R, s = axle.tyre_width / 2, axle.rim_half_width, TYRE_RADIUS, TYRE_SHOULDER
    side = [
        (TYRE_BEAD_TOP_R, b),
        (TYRE_BEAD_TOP_R + 13, hw - 2),
        (SIDEWALL_MAX_R - 27, hw),
        (SIDEWALL_MAX_R, hw),
    ]
    shoulder = [(SIDEWALL_MAX_R, hw), (R - 0.75 * s, hw), (R, hw - 0.25 * s), (R, hw - s)]
    return side, shoulder


def _axial_at(curves: Sequence[Sequence[Pt2]], r: float) -> float:
    for ctrl in curves:
        if ctrl[0][0] <= r <= ctrl[3][0]:
            lo, hi = 0.0, 1.0
            for _ in range(60):
                mid = 0.5 * (lo + hi)
                if _bezier(ctrl, mid)[0] < r:
                    lo = mid
                else:
                    hi = mid
            return _bezier(ctrl, 0.5 * (lo + hi))[1]
    raise ValueError(f"radius {r} is outside the sidewall")


def _tyre(c: _Corner) -> cq.Solid:
    s1, s2 = _tyre_curves(c.axle)
    b = c.axle.rim_half_width

    def m(q: Pt2) -> Pt2:
        return (q[0], -q[1])

    path = [
        (TYRE_BEAD_R, b),
        (TYRE_BEAD_TOP_R, b),
        (s1[1], s1[2], s1[3]),
        (s2[1], s2[2], s2[3]),
        m(s2[3]),  # flat slick tread
        (m(s2[2]), m(s2[1]), m(s2[0])),
        (m(s1[2]), m(s1[1]), m(s1[0])),
        (TYRE_BEAD_R, -b),
    ]
    return c.revolve((TYRE_BEAD_R, -b), path)


def _tyre_stripes(c: _Corner) -> cq.Compound:
    """Paired pinstripes on both sidewalls; each ring follows the sidewall curve."""
    curves = _tyre_curves(c.axle)
    rings = []
    for sgn in (1.0, -1.0):
        for r0, r1 in STRIPE_BANDS:
            a0, a1 = _axial_at(curves, r0), _axial_at(curves, r1)
            rings.append(
                c.ring(
                    [
                        (r0, sgn * (a0 - STRIPE_EMBED)),
                        (r1, sgn * (a1 - STRIPE_EMBED)),
                        (r1, sgn * (a1 + STRIPE_PROUD)),
                        (r0, sgn * (a0 + STRIPE_PROUD)),
                    ]
                )
            )
    return _compound(rings)


def _spoke(
    c: _Corner, theta: float, hub: tuple[float, float], rim: tuple[float, float]
) -> cq.Solid:
    """Tapered rectangular spoke from the centre ring to the barrel."""
    t = math.radians(theta)
    tang = Vec(-math.sin(t), 0, math.cos(t))
    p0, p1 = c.p(hub[0], theta, hub[1]), c.p(rim[0], theta, rim[1])
    depth = (p1 - p0).normalized().cross(tang).normalized()

    def rect(p: Vec, w: float, h: float) -> cq.Wire:
        u, v = tang * (w / 2), depth * (h / 2)
        return cq.Wire.makePolygon([p + u + v, p - u + v, p - u - v, p + u - v], close=True)

    return cq.Solid.makeLoft([rect(p0, 26, 20), rect(p1, 15, 13)], ruled=True)


def _rim(c: _Corner) -> cq.Solid:
    b, t, hf = c.axle.rim_half_width, RIM_FLANGE_T, c.axle.hub_face
    barrel = c.ring(
        [
            (RIM_INNER_R, -(b + t)),
            (RIM_FLANGE_R - 4, -(b + t)),
            (RIM_FLANGE_R, -(b + t) + 4),
            (RIM_FLANGE_R, -b - 4),
            (RIM_FLANGE_R - 4, -b),
            (RIM_SEAT_R, -b),
            (RIM_SEAT_R, b + 2),
            (RIM_INNER_R, b + 2),
        ]
    )
    centre = c.ring([(40, hf), (75, hf), (75, hf + 26), (68, hf + 33), (40, hf + 33)])
    spokes = [
        _spoke(c, 90 + i * 360 / SPOKE_COUNT, (62, hf + 17), (160, b - 16))
        for i in range(SPOKE_COUNT)
    ]
    return _fuse([barrel, centre, *spokes])


def _rim_lip(c: _Corner) -> cq.Solid:
    """Machined outboard flange and lip, overlapping the barrel."""
    b, t = c.axle.rim_half_width, RIM_FLANGE_T
    return c.ring(
        [
            (150, b - 6),
            (RIM_SEAT_R, b - 6),
            (RIM_SEAT_R, b),
            (RIM_FLANGE_R - 4, b),
            (RIM_FLANGE_R, b + 4),
            (RIM_FLANGE_R, b + 8),
            (RIM_FLANGE_R - 4, b + t),
            (RIM_INNER_R, b + t),
            (150, b + t - 6),
        ]
    )


def _hub(c: _Corner) -> cq.Solid:
    hf = c.axle.hub_face
    axle = _cyl(c.g(0, c.axle.hub_inboard_a, 0), c.g(0, hf + 40, 0), 44)
    flange = c.ring([(30, hf - 15), (62, hf - 15), (62, hf + 1), (30, hf + 1)])
    return _fuse([axle, flange])


def _wheel_nut(c: _Corner) -> cq.Solid:
    """Centre-lock nut: chamfered hex, domed cap, axle tip and locking pins."""
    hf = c.axle.hub_face
    a0, a1 = hf + 31, hf + 55
    plane = cq.Plane(origin=c.g(0, a0, 0), xDir=(1, 0, 0), normal=c.axis)
    hexa = cq.Workplane(plane).polygon(6, 94).extrude(a1 - a0).val()
    crown = c.ring([(18, a0), (42, a0), (47.5, a0 + 4), (47.5, a1 - 4), (42, a1), (18, a1)])
    cap = c.ring([(10, a1 - 2), (32, a1 - 2), (32, a1 + 8), (27, a1 + 12), (10, a1 + 12)])
    tip = _cyl(c.g(0, a1 + 8, 0), c.g(0, a1 + 18, 0), 14)
    pins = [_cyl(c.p(38, 30 + 60 * i, a1 - 2), c.p(38, 30 + 60 * i, a1 + 5), 4) for i in range(6)]
    return _fuse([hexa.intersect(crown), cap, tip, *pins])


# --------------------------------------------------------------------------
# Brakes
# --------------------------------------------------------------------------
def _brake_disc(c: _Corner) -> cq.Solid:
    R, h = c.axle.disc_radius, DISC_T / 2
    return c.ring(
        [
            (DISC_INNER_R, DISC_A - h),
            (R - 2, DISC_A - h),
            (R, DISC_A - h + 2),
            (R, DISC_A + h - 2),
            (R - 2, DISC_A + h),
            (DISC_INNER_R, DISC_A + h),
        ]
    )


def _disc_bell(c: _Corner) -> cq.Solid:
    return c.ring([(40, -22), (95, -22), (95, -4), (86, -4), (86, -12), (40, -12)])


def _caliper(c: _Corner) -> cq.Shape:
    """Monobloc caliper straddling the trailing edge of the disc."""
    (r0, r1), (a0, a1) = CALIPER_R, CALIPER_A
    body = c.sector([(r0, a0), (r1, a0), (r1, a1), (r0, a1)], CALIPER_THETA, CALIPER_SPAN)
    body = cq.Workplane().add(body).edges().fillet(3).val()
    pistons = []
    for k in (-1, 0, 1):
        ang = CALIPER_THETA + k * CALIPER_SPAN * 0.28
        pistons.append(_cyl(c.p(128, ang, a1 - 2), c.p(128, ang, a1 + 5), 11))
        pistons.append(_cyl(c.p(128, ang, a0 - 7), c.p(128, ang, a0 + 2), 11))
    return _fuse([body, *pistons])


def _brake_drum(c: _Corner) -> cq.Solid:
    """Static cooling drum shrouding the inboard side of the disc."""
    (r0, r1), (a0, a1) = DRUM_R, DRUM_A
    return c.ring([(r0, a0), (r1, a0), (r1, a1), (r0, a1)])


def _brake_duct_inlet(c: _Corner) -> cq.Shape:
    """Forward-facing inlet scoop feeding the drum through the rim bore.

    A rounded box with a 2.5 mm wall, open at the front face. It overlaps the
    drum at its outboard end.
    """
    a0, a1, t = c.axle.duct_a_inboard, -64.0, 2.5
    outer = c.box((-146, -78), (a0, a1), (-37, 37), fillet=10)
    inner = c.box((-160, -78 - t), (a0 + t, a1 - t), (-37 + t, 37 - t), fillet=10 - t)
    return _fuse([outer.cut(inner)])


# --------------------------------------------------------------------------
# Suspension
# --------------------------------------------------------------------------
def _upright(c: _Corner) -> cq.Shape:
    ax, hp = c.axle, c.hp
    parts: list[cq.Shape] = [
        c.box(ax.upright_x, ax.upright_a, (-128, 128), fillet=16),
        _cyl(c.g(0, ax.bearing_a[0], 0), c.g(0, ax.bearing_a[1], 0), ax.bearing_r),
    ]
    # caliper mounting lug, radial, just inboard of the caliper
    th = math.radians(CALIPER_THETA)
    tang = Vec(-math.sin(th), 0, math.cos(th))
    parts.append(
        _strut(c.p(30, CALIPER_THETA, -64), c.p(118, CALIPER_THETA, -64), (20, 9), (16, 9), tang)
    )

    if ax.high_upper_arm:
        # Swept extension: inboard through the rim bore, then up past the tyre
        # sidewall to the high upper ball joint.
        _, ua, uz = hp.upper_ball
        knee_r = 20.0
        z0 = 120.0
        a_start = ax.upright_a[1] - 18
        path = cq.Wire.assembleEdges(
            [
                cq.Edge.makeLine(c.g(0, a_start, z0), c.g(0, ua + knee_r, z0)),
                cq.Edge.makeThreePointArc(
                    c.g(0, ua + knee_r, z0),
                    c.g(0, ua + knee_r * (1 - math.sqrt(0.5)), z0 + knee_r * (1 - math.sqrt(0.5))),
                    c.g(0, ua, z0 + knee_r),
                ),
                cq.Edge.makeLine(c.g(0, ua, z0 + knee_r), c.g(0, ua, uz + 17)),
            ]
        )
        plane = cq.Plane(origin=c.g(0, a_start, z0), xDir=(1, 0, 0), normal=-c.axis)
        parts.append(cq.Workplane(plane).ellipse(22, 14).sweep(path, transition="round").val())
        # steering arm forward to the track-rod joint
        sx, sa, sz = hp.steer_out
        parts.append(_strut(c.g(0, sa, sz), c.g(sx, sa, sz), (14, 10), (12, 9), Vec(0, 0, 1)))
        # Keep the sphere's seam away from the steering-arm trim. Otherwise
        # the STEP reader can reconstruct the wrong side of a spherical face.
        parts.append(cq.Solid.makeSphere(14, c.g(sx, sa, sz), (1, 0, 0), angleDegrees1=-90))
    else:
        # trailing toe-link arm at hub height
        sx, sa, sz = hp.steer_out
        parts.append(_strut(c.g(40, sa, sz), c.g(sx, sa, sz), (14, 11), (12, 10), Vec(0, 0, 1)))
        parts.append(_sphere(c.g(sx, sa, sz), 14))
    return _fuse(parts)


def _wishbone(c: _Corner, ball: Pt3, inboards: Sequence[Pt3], node_r: float) -> cq.Shape:
    """Two streamlined elliptical legs meeting at a spherical ball-joint node.

    Each leg starts 4 mm behind the node centre. Caps meeting at the centre
    give an invalid boolean, and with a semi-major axis below node_r the caps
    stay hidden inside the sphere.
    """
    node = c.w(ball)
    legs = []
    for p in inboards:
        end = c.inboard(p)
        legs.append(_prism(node - (end - node).normalized() * 4.0, end, WISHBONE_SECTION))
    return _fuse([_sphere(node, node_r), *legs])


def _rod(c: _Corner, out: Pt3, inb: Pt3, sec: Pt2) -> cq.Solid:
    return _strut(c.w(out), c.inboard(inb), sec, sec)


def _drive_shaft(c: _Corner) -> tuple[cq.Shape, cq.Compound]:
    """Plunging driveshaft with CV housings (metal) and boots (rubber)."""
    p_in, p_out = c.inboard(c.hp.shaft_in), c.w(c.hp.shaft_out)
    n = (p_out - p_in).normalized()

    def at(a: float) -> float:  # distance along the shaft where it reaches axial position a
        return (c.g(0, a, 0).y - p_in.y) / n.y

    s_out0, s_out1 = at(-195), at(-132)
    shaft = _fuse(
        [
            _cyl(p_in, p_out, 20),
            _cyl(p_in, p_in + n * 48, 46),
            _cyl(p_in + n * s_out0, p_in + n * s_out1, 46),
        ]
    )
    boots = _compound(
        [
            cq.Solid.makeCone(42, 21, 52, p_in + n * 40, n),
            cq.Solid.makeCone(42, 21, 52, p_in + n * (s_out0 + 8), -n),
        ]
    )
    return shaft, boots


# --------------------------------------------------------------------------
# Assembly
# --------------------------------------------------------------------------
def _corner_parts(c: _Corner) -> list[Part]:
    ax, hp, pre = c.axle, c.hp, c.prefix
    parts = [
        Part(f"{pre}_tyre", "wheels", "rubber", _tyre(c)),
        Part(f"{pre}_tyre_stripes", "wheels", "red", _tyre_stripes(c)),
        Part(f"{pre}_rim", "wheels", "graphite", _rim(c)),
        Part(f"{pre}_rim_lip", "wheels", "silver", _rim_lip(c)),
        Part(f"{pre}_wheel_hub", "wheels", "silver", _hub(c)),
        Part(f"{pre}_wheel_nut", "wheels", "teal", _wheel_nut(c)),
        Part(f"{pre}_brake_disc", "brakes", "carbon", _brake_disc(c)),
        Part(f"{pre}_brake_disc_bell", "brakes", "graphite", _disc_bell(c)),
        Part(f"{pre}_brake_caliper", "brakes", "silver", _caliper(c)),
        Part(f"{pre}_brake_drum", "brakes", "carbon", _brake_drum(c)),
        Part(f"{pre}_brake_duct_inlet", "brakes", "carbon", _brake_duct_inlet(c)),
        Part(f"{pre}_upright", "suspension", "graphite", _upright(c)),
        Part(
            f"{pre}_upper_wishbone",
            "suspension",
            "carbon",
            _wishbone(c, hp.upper_ball, hp.upper_inboard, hp.upper_node_r),
        ),
        Part(
            f"{pre}_lower_wishbone",
            "suspension",
            "carbon",
            _wishbone(c, hp.lower_ball, hp.lower_inboard, hp.lower_node_r),
        ),
        Part(
            f"{pre}_{ax.rod_name}", "suspension", "carbon", _rod(c, hp.rod_out, hp.rod_in, (16, 10))
        ),
        Part(
            f"{pre}_{ax.steer_name}",
            "suspension",
            "carbon",
            _rod(c, hp.steer_out, hp.steer_in, (13, 6)),
        ),
    ]
    if hp.shaft_in is not None:
        shaft, boots = _drive_shaft(c)
        parts.append(Part(f"{pre}_drive_shaft", "suspension", "silver", shaft))
        parts.append(Part(f"{pre}_drive_shaft_boots", "suspension", "black", boots))
    return parts


def build() -> list[Part]:
    """All running-gear parts, ordered front-left, front-right, rear-left, rear-right."""
    parts: list[Part] = []
    for axle, hp in AXLES:
        for side in (-1, 1):
            parts.extend(_corner_parts(_Corner(axle, hp, side)))
    return parts


# --------------------------------------------------------------------------
# Validation
# --------------------------------------------------------------------------
_NAME_RE = re.compile(r"^[a-z][a-z0-9]*(_[a-z0-9]+)*$")
_ENVELOPE = ((-400.0, 4200.0), (-1050.0, 1050.0), (-1e-3, 720.0))


def validate(parts: Sequence[Part]) -> dict[str, object]:
    """Check names, groups, materials, validity, volumes and bounds."""
    problems: list[str] = []
    names = [p[0] for p in parts]
    if len(set(names)) != len(names):
        problems.append("duplicate names")
    volume = 0.0
    lo = [math.inf] * 3
    hi = [-math.inf] * 3
    for name, group, material, shape in parts:
        if not _NAME_RE.match(name):
            problems.append(f"{name}: not snake_case")
        if group not in GROUPS:
            problems.append(f"{name}: bad group {group}")
        if material not in MATERIALS:
            problems.append(f"{name}: bad material {material}")
        if not isinstance(shape, cq.Shape) or not shape.isValid():
            problems.append(f"{name}: invalid shape")
            continue
        solids = shape.Solids()
        if not solids or any(s.Volume() <= 0 for s in solids):
            problems.append(f"{name}: missing or non-positive solid volume")
        volume += shape.Volume()
        bb = shape.BoundingBox()
        for i, (v0, v1) in enumerate(((bb.xmin, bb.xmax), (bb.ymin, bb.ymax), (bb.zmin, bb.zmax))):
            lo[i], hi[i] = min(lo[i], v0), max(hi[i], v1)
            if v0 < _ENVELOPE[i][0] or v1 > _ENVELOPE[i][1]:
                problems.append(f"{name}: outside envelope on axis {'xyz'[i]}")
    if problems:
        raise ValueError("running gear validation failed:\n  " + "\n  ".join(problems))
    return {
        "count": len(parts),
        "volume_mm3": volume,
        "bounds": tuple(zip(lo, hi)),
        "groups": {g: sum(1 for p in parts if p[1] == g) for g in GROUPS},
    }


if __name__ == "__main__":
    import time

    t0 = time.perf_counter()
    built = build()
    summary = validate(built)
    print(
        f"{summary['count']} parts in {time.perf_counter() - t0:.1f}s, groups {summary['groups']}"
    )
    print("bounds", [(round(a, 1), round(b, 1)) for a, b in summary["bounds"]])
    for name, group, material, shape in built:
        print(f"  {name:38s} {group:10s} {material:9s} {shape.Volume() / 1e3:10.1f} cm3")
