import numpy as np
import cadquery as cq
from OCP.Geom import Geom_BSplineSurface
from OCP.TColgp import TColgp_Array2OfPnt
from OCP.TColStd import TColStd_Array1OfReal, TColStd_Array1OfInteger
from OCP.gp import gp_Pnt
from OCP.BRepBuilderAPI import (BRepBuilderAPI_MakeFace, BRepBuilderAPI_Sewing,
                                BRepBuilderAPI_MakeSolid)
from OCP.BRepClass3d import BRepClass3d_SolidClassifier
from OCP.TopAbs import TopAbs_IN
from OCP.TopoDS import TopoDS

HUB_POLES = [(9.6, 29.0), (9.6, 14.0), (17.0, 2.2)]
SHROUD_TOP = 30.0
LINES = {}

HUB_TRIM = 0.012
TIP_INSET = 0.3
BETA_INLET_HUB = 30.0
BETA_INLET_TIP = 58.0
BETA_MID = 10.0
BETA_OUTLET = 30.0
BETA_MID_AT = 0.55
BACKSWEEP_BLEND_FROM = 0.25
OUTLET_RAKE_RAD = 0.07
LE_THICK = 0.45
LE_LENGTH = 0.10
TE_FACTOR = 0.85
EMBED_SPAN = -0.07
SPAN_STATIONS = [EMBED_SPAN, 0.0, 0.12, 0.3, 0.5, 0.75, 1.0]
CHORD_STATIONS = 33
FINE = 1201


def bezier(poles, t):
    p = np.array(poles, float)
    t = np.asarray(t, float)[:, None]
    u = 1 - t
    return (u**3) * p[0] + 3 * u * u * t * p[1] + 3 * u * t * t * p[2] + t**3 * p[3]


def arc_resample(poles, first, outer_radius):
    fine = np.linspace(0, 1, 20000)
    last = np.interp(outer_radius, bezier(poles, fine)[:, 0], fine)
    dense = bezier(poles, np.linspace(first, last, 4000))
    length = np.r_[0, np.cumsum(np.linalg.norm(np.diff(dense, axis=0), axis=1))]
    m = np.linspace(0, 1, FINE) * length[-1]
    return np.c_[np.interp(m, length, dense[:, 0]), np.interp(m, length, dense[:, 1])]


M = np.linspace(0, 1, FINE)


def profiles(outlet_diameter, inlet_diameter, rim):
    outer, inner = outlet_diameter / 2, inlet_diameter / 2
    hub = [HUB_POLES[0], HUB_POLES[1], HUB_POLES[2], (outer, rim)]
    shroud = [(inner, SHROUD_TOP), (inner, 16.0), (inner + 4.0, 7.7), (outer, 7.7)]
    return hub, shroud


def configure(outlet_diameter, inlet_diameter, rim):
    hub, shroud = profiles(outlet_diameter, inlet_diameter, rim)
    edge = outlet_diameter / 2 - TIP_INSET
    LINES["hub"] = arc_resample(hub, HUB_TRIM, edge)
    LINES["shroud"] = arc_resample(shroud, 0.0, edge)


def smooth(x):
    x = np.clip(x, 0, 1)
    return x * x * (3 - 2 * x)


def streamline(s):
    return (1 - s) * LINES["hub"] + s * LINES["shroud"]


def beta_deg(s):
    inlet = BETA_INLET_HUB + (BETA_INLET_TIP - BETA_INLET_HUB) * s
    front = inlet + (BETA_MID - inlet) * smooth(M / BETA_MID_AT)
    back = BETA_MID + (BETA_OUTLET - BETA_MID) * smooth((M - BETA_MID_AT) / (1 - BETA_MID_AT))
    return np.where(M < BETA_MID_AT, front, back)


def cumulative(values, x):
    return np.r_[0, np.cumsum(0.5 * (values[1:] + values[:-1]) * np.diff(x))]


def theta_line(s, backsweep):
    line = streamline(s)
    length = np.r_[0, np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1))]
    base = beta_deg(s)
    wrap = cumulative(np.tan(np.radians(base)) / line[:, 0], length)
    theta = OUTLET_RAKE_RAD * (s - 0.5) + wrap[-1] - wrap
    ramp = smooth((M - BACKSWEEP_BLEND_FROM) / (1 - BACKSWEEP_BLEND_FROM))
    changed = base + (backsweep - BETA_OUTLET) * ramp
    extra = (np.tan(np.radians(changed)) - np.tan(np.radians(base))) / line[:, 0]
    return theta - cumulative(extra, length)


def thickness(s, m, start, root, tip):
    span = np.clip(s, 0, 1)
    full = np.interp(span, [0, 0.25, 1], [root, 0.55 * root + 0.45 * tip + 0.04, tip])
    x = np.clip((m - start) / LE_LENGTH, 0, 1)
    lead = np.sqrt(np.clip(1 - (1 - x) ** 2, 0, 1))
    trail = 1 - (1 - TE_FACTOR) * smooth((m - 0.8) / 0.2)
    return (LE_THICK + (full - LE_THICK) * lead) * trail


def chord_stations(start):
    u = np.linspace(0, 1, CHORD_STATIONS)
    clustered = 0.65 * u + 0.35 * (1 - np.cos(np.pi * u)) / 2
    clustered = np.where(u < 0.5, u**1.45 * 0.5**-0.45, clustered)
    u = 0.5 * clustered + 0.5 * u
    return start + (1 - start) * u


def surface_points(backsweep, start, root, tip):
    ms = chord_stations(start)
    ds = 0.01
    sides = [np.zeros((len(ms), len(SPAN_STATIONS), 3)) for _ in range(3)]
    for j, s in enumerate(SPAN_STATIONS):
        line = streamline(s)
        theta = theta_line(s, backsweep)
        theta_up = theta_line(s + ds, backsweep)
        other = streamline(s + ds)
        r, z = line[:, 0], line[:, 1]
        length = np.r_[0, np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1))]
        d_m = r * np.gradient(theta, length)
        span_len = np.linalg.norm(other - line, axis=1) / ds
        d_s = r * (theta_up - theta) / ds / np.maximum(span_len, 1e-6)
        rm, zm, th = (np.interp(ms, M, v) for v in (r, z, theta))
        slope = np.sqrt(1 + np.interp(ms, M, d_m) ** 2 + 0.5 * np.interp(ms, M, d_s) ** 2)
        half = thickness(s, ms, start, root, tip) * slope / (2 * rm)
        for k, offset in enumerate((half, -half, 0 * half)):
            a = th + offset
            sides[k][:, j] = np.c_[rm * np.cos(a), rm * np.sin(a), zm]
    return sides


def knots_for(params, degree):
    n = len(params)
    inner = [np.mean(params[j:j + degree]) for j in range(1, n - degree)]
    return np.r_[[0] * (degree + 1), inner, [1] * (degree + 1)]


def basis_matrix(params, knots, degree):
    n = len(knots) - degree - 1
    out = np.zeros((len(params), n))
    for row, u in enumerate(params):
        span = n - 1 if u >= knots[n] else np.searchsorted(knots, u, side="right") - 1
        vals = [1.0]
        for p in range(1, degree + 1):
            new = [0.0] * (p + 1)
            for i in range(p):
                left, right = knots[span - p + 1 + i], knots[span + 1 + i]
                w = vals[i] / (right - left)
                new[i] += (right - u) * w
                new[i + 1] += (u - left) * w
            vals = new
        out[row, span - degree:span + 1] = vals
    return out


def interpolate(grid, u_par, v_par):
    ku, kv = knots_for(u_par, 3), knots_for(v_par, 3)
    nu, nv = basis_matrix(u_par, ku, 3), basis_matrix(v_par, kv, 3)
    poles = np.zeros_like(grid)
    for c in range(3):
        tmp = np.linalg.solve(nu, grid[:, :, c])
        poles[:, :, c] = np.linalg.solve(nv, tmp.T).T
    return poles, ku, kv


def occ_knots(knots):
    values, counts = np.unique(np.round(knots, 12), return_counts=True)
    k = TColStd_Array1OfReal(1, len(values))
    m = TColStd_Array1OfInteger(1, len(values))
    for i, (value, count) in enumerate(zip(values, counts), 1):
        k.SetValue(i, float(value))
        m.SetValue(i, int(count))
    return k, m


def face(poles, ku, kv, du, dv):
    nu, nv = poles.shape[:2]
    arr = TColgp_Array2OfPnt(1, nu, 1, nv)
    for i in range(nu):
        for j in range(nv):
            arr.SetValue(i + 1, j + 1, gp_Pnt(*[float(c) for c in poles[i, j]]))
    uk, um = occ_knots(ku)
    vk, vm = occ_knots(kv)
    surface = Geom_BSplineSurface(arr, uk, vk, um, vm, du, dv)
    return BRepBuilderAPI_MakeFace(surface, 1e-7).Face()


def blade(backsweep, start=0.0, root=1.5, tip=0.85):
    pressure, suction, _ = surface_points(backsweep, start, root, tip)
    u_par = np.linspace(0, 1, pressure.shape[0])
    v_par = (np.array(SPAN_STATIONS) - SPAN_STATIONS[0]) / (SPAN_STATIONS[-1] - SPAN_STATIONS[0])
    a, ku, kv = interpolate(pressure, u_par, v_par)
    b, _, _ = interpolate(suction, u_par, v_par)
    line = [0, 0, 1, 1]
    faces = [face(a, ku, kv, 3, 3), face(b, ku, kv, 3, 3)]
    for end in (0, -1):
        faces.append(face(np.stack([a[end], b[end]]), line, kv, 1, 3))
        faces.append(face(np.stack([a[:, end], b[:, end]]), line, ku, 1, 3))
    sewing = BRepBuilderAPI_Sewing(1e-5)
    for f in faces:
        sewing.Add(f)
    sewing.Perform()
    solid = BRepBuilderAPI_MakeSolid(TopoDS.Shell_s(sewing.SewedShape())).Solid()
    probe = BRepClass3d_SolidClassifier(solid)
    probe.PerformInfinitePoint(1e-6)
    if probe.State() == TopAbs_IN:
        solid = TopoDS.Solid_s(solid.Reversed())
    return cq.Shape.cast(solid)
