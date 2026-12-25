import math
import cadquery as cq
from blades import blade, configure, profiles, HUB_POLES

BACK_BOSS_DEPTH = 5.0
BOSS_CHAMFER = 0.8
BACK_WEB_RADIUS = 17.0
BACK_WEB_DROP = -1.2
RIM_CHAMFER = 0.6
NOSE_RADIUS = HUB_POLES[0][0]
NOSE_TOP = 33.6
NOSE_CHAMFER = 1.4
NOSE_LAND = 6.0
DRIVE_HEIGHT = 5.6
DRIVE_CHAMFER = 0.9
CUT_NOSE_ANGLES = (279.0, 315.0)
CUT_NOSE_RADIUS = 2.6
CUT_NOSE_DEPTH = 1.5
CUT_BACK_ANGLES = (133.0, 193.0)
CUT_BACK_RADIUS = 30.0
CUT_BACK_DEPTH = 0.7
CUT_BACK_LENGTH_DEG = 26.0
CUT_RIM_ANGLES = (253.0, 283.0)
CUT_RIM_TOOL_RADIUS = 5.0
CUT_RIM_DEPTH = 1.3


def polar(radius, degrees):
    a = math.radians(degrees)
    return radius * math.cos(a), radius * math.sin(a)


def hub_body(p):
    bore = p["bore_diameter_mm"] / 2
    boss = p["back_boss_diameter_mm"] / 2
    disc = p["outlet_diameter_mm"] / 2
    rim = p["back_disc_rim_mm"]
    plain_top = NOSE_CHAMFER
    poles = profiles(p["outlet_diameter_mm"], p["inlet_diameter_mm"], rim)[0]
    hub = [cq.Vector(r, 0, z) for r, z in reversed(poles)]
    pts = [
        (bore, -BACK_BOSS_DEPTH),
        (boss - BOSS_CHAMFER, -BACK_BOSS_DEPTH),
        (boss, -BACK_BOSS_DEPTH + BOSS_CHAMFER),
        (boss, BACK_WEB_DROP - 1.0),
        (boss + 1.0, BACK_WEB_DROP),
        (BACK_WEB_RADIUS, BACK_WEB_DROP),
        (BACK_WEB_RADIUS + 3.0, 0.0),
        (disc - RIM_CHAMFER, 0.0),
        (disc, RIM_CHAMFER),
        (disc, rim),
    ]
    vec = [cq.Vector(r, 0, z) for r, z in pts]
    edges = [cq.Edge.makeLine(a, b) for a, b in zip(vec, vec[1:])]
    edges.append(bezier_edge(hub))
    top = [hub[-1], cq.Vector(NOSE_RADIUS, 0, NOSE_TOP - plain_top),
           cq.Vector(NOSE_RADIUS - plain_top, 0, NOSE_TOP),
           cq.Vector(bore + 0.5, 0, NOSE_TOP),
           cq.Vector(bore, 0, NOSE_TOP - 0.5),
           vec[0]]
    edges += [cq.Edge.makeLine(a, b) for a, b in zip(top, top[1:])]
    wire = cq.Wire.assembleEdges(edges)
    return revolve(wire)


def revolve(wire):
    return cq.Solid.revolve(cq.Face.makeFromWires(wire), 360, cq.Vector(0, 0, 0), cq.Vector(0, 0, 1))


def bezier_edge(poles):
    from OCP.Geom import Geom_BezierCurve
    from OCP.TColgp import TColgp_Array1OfPnt
    from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge
    arr = TColgp_Array1OfPnt(1, len(poles))
    for i, p in enumerate(poles, 1):
        arr.SetValue(i, p.toPnt())
    return cq.Edge(BRepBuilderAPI_MakeEdge(Geom_BezierCurve(arr)).Edge())


def drive_nose(flats, bore_radius):
    z0 = NOSE_TOP - 0.2
    height = DRIVE_HEIGHT + 0.2
    across = flats / math.cos(math.radians(30))
    hexes = [cq.Workplane("XY").workplane(offset=z0).polygon(6, across).extrude(height)
             .rotate((0, 0, 0), (0, 0, 1), turn).val() for turn in (0, 30)]
    body = hexes[0].fuse(hexes[1]).clean()
    reach = across / 2 + 0.2
    top = z0 + height
    cone = cq.Solid.makeCone(reach + DRIVE_CHAMFER + 1.0, flats / 2 - 0.2,
                             reach + DRIVE_CHAMFER + 1.0 - (flats / 2 - 0.2),
                             cq.Vector(0, 0, top - (reach + DRIVE_CHAMFER + 1.0 - (flats / 2 - 0.2))),
                             cq.Vector(0, 0, 1))
    cone_base = top - (reach + DRIVE_CHAMFER + 1.0 - (flats / 2 - 0.2))
    below = cq.Solid.makeCylinder(reach + 2, cone_base - z0 + 2.0, cq.Vector(0, 0, z0 - 2.0), cq.Vector(0, 0, 1))
    body = body.intersect(cone.fuse(below))
    bore = cq.Solid.makeCylinder(bore_radius, 20, cq.Vector(0, 0, z0 - 5), cq.Vector(0, 0, 1))
    return body.cut(bore)


def balance_cuts(disc):
    tools = []
    for angle in CUT_NOSE_ANGLES:
        x, y = polar(NOSE_RADIUS + CUT_NOSE_RADIUS - CUT_NOSE_DEPTH, angle)
        tools.append(cq.Solid.makeCylinder(CUT_NOSE_RADIUS, 4.0, cq.Vector(x, y, NOSE_TOP - 2.6),
                                           cq.Vector(0, 0, 1)))
    for angle in CUT_RIM_ANGLES:
        x, y = polar(disc + CUT_RIM_TOOL_RADIUS - CUT_RIM_DEPTH, angle)
        tools.append(cq.Solid.makeCylinder(CUT_RIM_TOOL_RADIUS, 6.0, cq.Vector(x, y, -2.0),
                                           cq.Vector(0, 0, 1)))
    for angle in CUT_BACK_ANGLES:
        half = CUT_BACK_LENGTH_DEG / 2
        ring = cq.Solid.makeTorus(CUT_BACK_RADIUS, 2.5, cq.Vector(0, 0, -2.5 + CUT_BACK_DEPTH),
                                  cq.Vector(0, 0, 1))
        sector = cq.Workplane("XY").workplane(offset=-4).moveTo(0, 0) \
            .lineTo(*polar(45, angle - half)).threePointArc(polar(45, angle), polar(45, angle + half)) \
            .close().extrude(6).val()
        tools.append(ring.intersect(sector))
    return tools


def patterned(solid, count, phase):
    return [solid.rotate((0, 0, 0), (0, 0, 1), (i + phase) * 360 / count) for i in range(count)]


def build(p):
    configure(p["outlet_diameter_mm"], p["inlet_diameter_mm"], p["back_disc_rim_mm"])
    body = hub_body(p)
    shape = {"backsweep": p["backsweep_deg"], "root": p["blade_root_thickness_mm"],
             "tip": p["blade_tip_thickness_mm"]}
    parts = []
    if p["full_blades"]:
        parts += patterned(blade(**shape), p["full_blades"], 0)
    if p["splitter_blades"]:
        short = blade(start=p["splitter_start_fraction"], **shape)
        parts += patterned(short, p["splitter_blades"], 0.5)
    if p["drive_nose"] != "none":
        parts.append(drive_nose(p["drive_across_flats_mm"], p["bore_diameter_mm"] / 2))
    if parts:
        body = body.fuse(*parts)
    if p["balance_cuts"] == "yes":
        body = body.cut(*balance_cuts(p["outlet_diameter_mm"] / 2))
    return body.clean()
