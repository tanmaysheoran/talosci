"""Two-dimensional gmsh mesh of the rear-wing midspan section, extruded one cell deep for OpenFOAM.

Frame: CAD (x, z) in mm maps to OpenFOAM (x, y) in m; the single cell layer spans z in [0, span].
Flow is +x, CAD up (+z) is OpenFOAM +y.
"""

from __future__ import annotations

import hashlib
from dataclasses import asdict, dataclass
from pathlib import Path

import numpy as np

ELEMENTS = ("mainplane", "flap")
# Patch name -> OpenFOAM patch type written into constant/polyMesh/boundary after gmshToFoam.
PATCH_TYPES = {
    "inlet": "patch",
    "outlet": "patch",
    "sides": "patch",
    "mainplane": "wall",
    "flap": "wall",
    "frontAndBack": "empty",
}


@dataclass(frozen=True)
class MeshSettings:
    wall_size: float = 1.5e-3  # m, target edge length on both foils
    edge_size: float = 0.6e-3  # m, at leading and trailing edges
    growth: float = 0.17  # dh/dd: element size grows linearly with distance (about 17 % per cell)
    wake_size: float = 6.0e-3  # m, along the wake line behind the flap trailing edge
    wake_growth: float = 0.10  # dh/dd away from the wake line
    wake_length_chords: float = 1.5
    far_size: float = 0.5  # m, cap on element size
    # gmsh elements per 2*pi of curvature radius. Keep 0: in gmsh 5.0 curvature sizing on geo
    # splines is extremely slow (about 18 s per 120-point curve); LE/TE refinement is explicit instead.
    curvature_points: int = 0
    upstream_chords: float = 8.0
    downstream_chords: float = 15.0
    lateral_chords: float = 8.0
    span: float = 0.01  # m, extrusion depth (one cell)
    corner_angle_deg: float = 30.0  # polyline turning angle treated as a sharp corner

    def as_dict(self) -> dict:
        return asdict(self)


@dataclass(frozen=True)
class Reference:
    """Fixed reference frame taken from the baseline (flap_delta_deg=0) section, in OpenFOAM metres."""

    x_le: float
    x_te: float
    y_min: float
    y_max: float

    @property
    def chord(self) -> float:
        return self.x_te - self.x_le

    @property
    def y_mid(self) -> float:
        return 0.5 * (self.y_min + self.y_max)

    def domain(self, s: MeshSettings) -> dict[str, float]:
        c = self.chord
        return {
            "x_min": self.x_le - s.upstream_chords * c,
            "x_max": self.x_te + s.downstream_chords * c,
            "y_min": self.y_mid - s.lateral_chords * c,
            "y_max": self.y_mid + s.lateral_chords * c,
        }

    def as_dict(self) -> dict:
        return {**asdict(self), "chord": self.chord, "y_mid": self.y_mid}


class GeometryError(ValueError):
    """The supplied section violates the rear_profile contract or cannot be meshed."""


# --------------------------------------------------------------------------- validation


def _orient(p, q, r):
    return (q[..., 0] - p[..., 0]) * (r[..., 1] - p[..., 1]) - (q[..., 1] - p[..., 1]) * (
        r[..., 0] - p[..., 0]
    )


def _crossings(a: np.ndarray, b: np.ndarray) -> int:
    """Count proper crossings between the closed polygon edges of a and b."""
    a0, a1 = a[:, None, :], np.roll(a, -1, axis=0)[:, None, :]
    b0, b1 = b[None, :, :], np.roll(b, -1, axis=0)[None, :, :]
    d1, d2 = _orient(b0, b1, a0), _orient(b0, b1, a1)
    d3, d4 = _orient(a0, a1, b0), _orient(a0, a1, b1)
    return int(np.count_nonzero((d1 * d2 < 0) & (d3 * d4 < 0)))


def _min_distance(a: np.ndarray, b: np.ndarray) -> float:
    """Minimum distance between two closed polylines (vertices of each to edges of the other)."""

    def pts_to_edges(p, poly):
        s0, s1 = poly, np.roll(poly, -1, axis=0)
        d = s1 - s0
        l2 = np.maximum((d * d).sum(1), 1e-300)
        t = np.clip(((p[:, None, :] - s0[None]) * d[None]).sum(2) / l2[None], 0.0, 1.0)
        proj = s0[None] + t[..., None] * d[None]
        return float(np.sqrt(((p[:, None, :] - proj) ** 2).sum(2)).min())

    return min(pts_to_edges(a, b), pts_to_edges(b, a))


def _inside(points: np.ndarray, poly: np.ndarray) -> np.ndarray:
    x, y = points[:, 0][:, None], points[:, 1][:, None]
    x0, y0 = poly[:, 0][None], poly[:, 1][None]
    x1, y1 = np.roll(poly[:, 0], -1)[None], np.roll(poly[:, 1], -1)[None]
    cond = (y0 > y) != (y1 > y)
    with np.errstate(divide="ignore", invalid="ignore"):
        xc = x0 + (y - y0) * (x1 - x0) / (y1 - y0)
    return (np.count_nonzero(cond & (x < xc), axis=1) % 2) == 1


def _signed_area(p: np.ndarray) -> float:
    q = np.roll(p, -1, axis=0)
    return 0.5 * float((p[:, 0] * q[:, 1] - q[:, 0] * p[:, 1]).sum())


def validate_profile(profile: dict) -> tuple[dict[str, np.ndarray], dict]:
    """Check the rear_profile contract and return OpenFOAM-frame polygons (m) plus a report."""
    if not isinstance(profile, dict) or set(profile) != set(ELEMENTS):
        got = sorted(profile) if isinstance(profile, dict) else type(profile).__name__
        raise GeometryError(f"rear_profile must return keys {list(ELEMENTS)}, got {got}")
    polys: dict[str, np.ndarray] = {}
    report: dict = {"elements": {}}
    for name in ELEMENTS:
        pts = np.asarray(profile[name], dtype=float)
        if pts.ndim != 2 or pts.shape[1] != 2 or len(pts) < 8:
            raise GeometryError(
                f"{name}: expected a list of at least 8 (x, z) pairs, got shape {pts.shape}"
            )
        if not np.all(np.isfinite(pts)):
            raise GeometryError(f"{name}: non-finite coordinates")
        edges = np.linalg.norm(np.roll(pts, -1, axis=0) - pts, axis=1)
        if edges.min() <= 1e-9:
            i = int(edges.argmin())
            j = (i + 1) % len(pts)
            raise GeometryError(
                f"{name}: zero-length edge between points {i} and {j} {pts[i].tolist()}"
                " (duplicate closing endpoint or repeated point)"
            )
        n_cross = _crossings(pts, pts)
        if n_cross:
            raise GeometryError(
                f"{name}: polygon self-intersects ({n_cross // 2} crossing edge pairs)"
            )
        poly = pts * 1e-3  # mm -> m; CAD z becomes OpenFOAM y
        polys[name] = poly
        report["elements"][name] = {
            "points": len(pts),
            "x_mm": [float(pts[:, 0].min()), float(pts[:, 0].max())],
            "z_mm": [float(pts[:, 1].min()), float(pts[:, 1].max())],
            "area_mm2": abs(_signed_area(pts)),
            "orientation": "ccw" if _signed_area(pts) > 0 else "cw",
            "min_edge_mm": float(edges.min()),
            "max_edge_mm": float(edges.max()),
        }
    m, f = (np.asarray(profile[k], dtype=float) for k in ELEMENTS)
    if _crossings(m, f):
        raise GeometryError("mainplane and flap polygons intersect")
    if _inside(f, m).any() or _inside(m, f).any():
        raise GeometryError("one element lies inside the other")
    report["slot_min_gap_mm"] = _min_distance(m, f)
    return polys, report


def reference_from(polys: dict[str, np.ndarray]) -> Reference:
    allp = np.vstack([polys[k] for k in ELEMENTS])
    return Reference(
        x_le=float(allp[:, 0].min()),
        x_te=float(allp[:, 0].max()),
        y_min=float(allp[:, 1].min()),
        y_max=float(allp[:, 1].max()),
    )


def _split_indices(poly: np.ndarray, corner_angle_deg: float) -> list[int]:
    """Break points for spline chains: sharp corners plus the min-x (LE) and max-x (TE) vertices."""
    v1 = poly - np.roll(poly, 1, axis=0)
    v2 = np.roll(poly, -1, axis=0) - poly
    cross = v1[:, 0] * v2[:, 1] - v1[:, 1] * v2[:, 0]
    turn = np.degrees(np.abs(np.arctan2(cross, (v1 * v2).sum(1))))
    idx = set(np.flatnonzero(turn > corner_angle_deg).tolist())
    idx.add(int(poly[:, 0].argmin()))
    idx.add(int(poly[:, 0].argmax()))
    return sorted(idx)


# --------------------------------------------------------------------------- meshing


def build_mesh(
    polys: dict[str, np.ndarray],
    ref: Reference,
    settings: MeshSettings,
    msh_path: Path,
    *,
    verbose: bool = False,
) -> dict:
    """Mesh the section with gmsh, extrude one prism layer and write ASCII MSH 2.2 for gmshToFoam."""
    import gmsh

    s = settings
    dom = ref.domain(s)
    msh_path.parent.mkdir(parents=True, exist_ok=True)
    gmsh.initialize(readConfigFiles=False, interruptible=False)
    try:
        opt = gmsh.option.setNumber
        opt("General.Terminal", 1 if verbose else 0)
        opt("General.NumThreads", 1)
        opt("Mesh.Algorithm", 6)  # Frontal-Delaunay
        opt("Mesh.MeshSizeExtendFromBoundary", 0)
        opt("Mesh.MeshSizeFromPoints", 0)
        opt("Mesh.MeshSizeFromCurvature", int(s.curvature_points))
        opt("Mesh.MeshSizeMax", s.far_size)
        opt("Mesh.MeshSizeMin", 0.5 * s.edge_size)
        opt("Mesh.Smoothing", 5)
        opt("Mesh.MshFileVersion", 2.2)
        opt("Mesh.Binary", 0)
        opt("Mesh.SaveAll", 0)
        gmsh.model.add("rear_wing_midspan")
        geo = gmsh.model.geo

        corners = [
            (dom["x_min"], dom["y_min"]),
            (dom["x_max"], dom["y_min"]),
            (dom["x_max"], dom["y_max"]),
            (dom["x_min"], dom["y_max"]),
        ]
        cp = [geo.addPoint(x, y, 0.0) for x, y in corners]
        bottom, outlet, top, inlet = (geo.addLine(cp[i], cp[(i + 1) % 4]) for i in range(4))
        outer_curves = [bottom, outlet, top, inlet]
        loops = [geo.addCurveLoop(outer_curves)]
        curve_group = {bottom: "sides", outlet: "outlet", top: "sides", inlet: "inlet"}
        ordered_curves = list(outer_curves)
        foil_curves: list[int] = []
        edge_points: list[int] = []
        chains: dict[str, int] = {}
        longest = 0.0

        for name in ELEMENTS:
            poly = polys[name]
            pt = [geo.addPoint(float(x), float(y), 0.0) for x, y in poly]
            splits = _split_indices(poly, s.corner_angle_deg)
            curves = []
            for k, a in enumerate(splits):
                b = splits[(k + 1) % len(splits)]
                idx = (
                    list(range(a, b + 1))
                    if b > a
                    else list(range(a, len(poly))) + list(range(b + 1))
                )
                tags = [pt[i] for i in idx]
                curves.append(geo.addLine(*tags) if len(tags) == 2 else geo.addSpline(tags))
                longest = max(
                    longest, float(np.linalg.norm(np.diff(poly[idx], axis=0), axis=1).sum())
                )
            loops.append(geo.addCurveLoop(curves))
            for c in curves:
                curve_group[c] = name
            ordered_curves += curves
            foil_curves += curves
            chains[name] = len(curves)
            edge_points += [pt[int(poly[:, 0].argmin())], pt[int(poly[:, 0].argmax())]]

        surface = geo.addPlaneSurface(loops)
        ext = geo.extrude([(2, surface)], 0.0, 0.0, s.span, numElements=[1], recombine=True)
        geo.synchronize()

        top_surface = ext[0][1]
        volume = ext[1][1]
        if ext[1][0] != 3:
            raise GeometryError(f"unexpected gmsh extrude output: {ext[:3]}")
        laterals = [t for d, t in ext[2:] if d == 2]
        if len(laterals) != len(ordered_curves):
            raise GeometryError(
                f"extrusion produced {len(laterals)} lateral surfaces for {len(ordered_curves)} curves"
            )
        # gmsh reverses hole loops when extruding, so classify each lateral surface by the
        # in-plane bounding box of its source curve rather than by output order.
        groups: dict[str, list[int]] = {k: [] for k in PATCH_TYPES}
        groups["frontAndBack"] = [surface, top_surface]
        curve_boxes = {
            c: np.take(gmsh.model.getBoundingBox(1, c), [0, 1, 3, 4]) for c in ordered_curves
        }
        for lateral in laterals:
            lb = np.take(gmsh.model.getBoundingBox(2, lateral), [0, 1, 3, 4])
            hits = {curve_group[c] for c, cb in curve_boxes.items() if np.abs(cb - lb).max() < 1e-7}
            if len(hits) != 1:
                raise GeometryError(
                    f"cannot classify extruded surface {lateral}: candidate patches {sorted(hits)}"
                )
            groups[hits.pop()].append(lateral)
        counts = {k: len(v) for k, v in groups.items()}
        expected = {
            k: sum(1 for c in ordered_curves if curve_group[c] == k)
            for k in PATCH_TYPES
            if k != "frontAndBack"
        }
        if any(counts[k] != n for k, n in expected.items()):
            raise GeometryError(f"lateral surface classification mismatch: {counts} vs {expected}")
        for name, tags in groups.items():
            gmsh.model.setPhysicalName(2, gmsh.model.addPhysicalGroup(2, tags), name)
        gmsh.model.setPhysicalName(3, gmsh.model.addPhysicalGroup(3, [volume]), "fluid")

        # Size field: linear growth from the foils, finer at LE/TE, and a band along the wake line.
        field = gmsh.model.mesh.field
        f_dist = field.add("Distance")
        field.setNumbers(f_dist, "CurvesList", foil_curves)
        field.setNumber(f_dist, "Sampling", int(min(4000, max(200, 2.0 * longest / s.wall_size))))
        f_wall = field.add("MathEval")
        field.setString(f_wall, "F", f"{s.wall_size!r} + {s.growth!r}*F{f_dist}")
        f_pdist = field.add("Distance")
        field.setNumbers(f_pdist, "PointsList", edge_points)
        f_edge = field.add("MathEval")
        field.setString(f_edge, "F", f"{s.edge_size!r} + {s.growth!r}*F{f_pdist}")
        flap = polys["flap"]
        x0, y0 = (float(v) for v in flap[int(flap[:, 0].argmax())])
        x1 = x0 + s.wake_length_chords * ref.chord
        # distance to the horizontal segment y=y0, x in [x0, x1]; clamp(x) = (x0 + x1 + |x-x0| - |x-x1|)/2
        clamp = f"(({x0!r}) + ({x1!r}) + Abs(x - ({x0!r})) - Abs(x - ({x1!r})))/2"
        wake_d = f"Sqrt((x - {clamp})*(x - {clamp}) + (y - ({y0!r}))*(y - ({y0!r})))"
        f_wake = field.add("MathEval")
        field.setString(f_wake, "F", f"{s.wake_size!r} + {s.wake_growth!r}*{wake_d}")
        f_min = field.add("Min")
        field.setNumbers(f_min, "FieldsList", [f_wall, f_edge, f_wake])
        field.setAsBackgroundMesh(f_min)

        gmsh.model.mesh.generate(3)

        tri_types, tri_tags, _ = gmsh.model.mesh.getElements(2, surface)
        if list(tri_types) != [2]:
            raise GeometryError(f"base surface has non-triangle elements: types {list(tri_types)}")
        vol_types, vol_tags, _ = gmsh.model.mesh.getElements(3, volume)
        if list(vol_types) != [6]:
            raise GeometryError(f"volume is not pure prisms: types {list(vol_types)}")
        n_cells = len(vol_tags[0])
        if n_cells != len(tri_tags[0]):
            raise GeometryError(f"{n_cells} prisms for {len(tri_tags[0])} base triangles")
        q = np.asarray(gmsh.model.mesh.getElementQualities(tri_tags[0], "minSICN"))
        wall_edges = {}
        for name in ELEMENTS:
            n = 0
            for c in foil_curves:
                if curve_group[c] == name:
                    _, etags, _ = gmsh.model.mesh.getElements(1, c)
                    n += sum(len(t) for t in etags)
            wall_edges[name] = n
        node_tags, _, _ = gmsh.model.mesh.getNodes()
        gmsh.write(str(msh_path))
    finally:
        gmsh.finalize()

    digest = hashlib.sha256(msh_path.read_bytes()).hexdigest()
    return {
        "msh_file": msh_path.name,
        "msh_sha256": digest,
        "cells": n_cells,
        "gmsh_nodes": len(node_tags),
        "wall_edges": wall_edges,
        "spline_chains": chains,
        "triangle_min_sicn": {
            "min": float(q.min()),
            "p01": float(np.percentile(q, 1)),
            "mean": float(q.mean()),
        },
        "wake_line_m": {"x0": x0, "x1": x1, "y": y0},
        "domain_m": dom,
    }


def profile_digest(profile: dict) -> str:
    """Stable digest of the raw section coordinates as returned by rear_profile."""
    h = hashlib.sha256()
    for name in ELEMENTS:
        h.update(name.encode())
        h.update(np.ascontiguousarray(np.asarray(profile[name], dtype="<f8")).tobytes())
    return h.hexdigest()
