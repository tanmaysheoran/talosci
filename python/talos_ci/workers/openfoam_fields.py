from __future__ import annotations

import math
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any


def _read_floats_from_tokens(tokens: list[str], pos: int, count: int) -> tuple[list[float], int]:
    end = min(len(tokens), pos + count)
    vals = [float(t) for t in tokens[pos:end]]
    return vals, end


def parse_legacy_vtk_polydata(vtk_path: Path) -> dict[str, Any]:
    """Parse an ASCII Legacy VTK POLYDATA file produced by OpenFOAM `surfaces` functionObject.

    Supports POINTS, POLYGONS (fan-triangulated), POINT_DATA and CELL_DATA with FIELD/SCALARS/VECTORS.
    Cell-centered fields are automatically averaged onto vertices for smooth WebGL vertex shading.
    """
    text = vtk_path.read_text(encoding="utf-8", errors="replace")
    lines = text.splitlines()
    if len(lines) < 5 or not lines[0].startswith("# vtk DataFile"):
        raise ValueError(f"Not a legacy VTK file: {vtk_path}")
    if lines[2].strip().upper() != "ASCII":
        raise ValueError(f"Only ASCII VTK polydata is supported (got {lines[2].strip()!r}): {vtk_path}")

    tokens = " ".join(lines[3:]).split()
    n_tok = len(tokens)
    i = 0

    points: list[float] = []
    n_points = 0
    raw_polys: list[list[int]] = []
    point_fields: dict[str, tuple[int, list[float]]] = {}
    cell_fields: dict[str, tuple[int, list[float]]] = {}
    section = ""
    section_count = 0

    while i < n_tok:
        tok = tokens[i]
        upper = tok.upper()
        if upper == "DATASET":
            i += 2
            continue
        if upper == "POINTS" and i + 2 < n_tok:
            n_points = int(tokens[i + 1])
            i += 3
            points, i = _read_floats_from_tokens(tokens, i, n_points * 3)
            continue
        if upper == "POLYGONS" and i + 2 < n_tok:
            n_polys = int(tokens[i + 1])
            i += 3
            for _ in range(n_polys):
                if i >= n_tok:
                    break
                k = int(tokens[i])
                i += 1
                poly = [int(tokens[j]) for j in range(i, min(n_tok, i + k))]
                i += k
                if len(poly) >= 3:
                    raw_polys.append(poly)
            continue
        if upper in {"POINT_DATA", "CELL_DATA"} and i + 1 < n_tok:
            section = upper
            section_count = int(tokens[i + 1])
            i += 2
            continue
        if upper == "FIELD" and i + 2 < n_tok:
            num_arrays = int(tokens[i + 2])
            i += 3
            target = point_fields if section == "POINT_DATA" else cell_fields
            for _ in range(num_arrays):
                if i + 3 >= n_tok:
                    break
                name = tokens[i]
                n_comp = int(tokens[i + 1])
                n_tuples = int(tokens[i + 2])
                i += 4
                vals, i = _read_floats_from_tokens(tokens, i, n_comp * n_tuples)
                target[name] = (n_comp, vals)
            continue
        if upper == "SCALARS" and i + 2 < n_tok:
            name = tokens[i + 1]
            i += 3
            n_comp = 1
            if i < n_tok and tokens[i].isdigit():
                n_comp = int(tokens[i])
                i += 1
            if i + 1 < n_tok and tokens[i].upper() == "LOOKUP_TABLE":
                i += 2
            vals, i = _read_floats_from_tokens(tokens, i, section_count * n_comp)
            target = point_fields if section == "POINT_DATA" else cell_fields
            target[name] = (n_comp, vals)
            continue
        if upper == "VECTORS" and i + 2 < n_tok:
            name = tokens[i + 1]
            i += 3
            vals, i = _read_floats_from_tokens(tokens, i, section_count * 3)
            target = point_fields if section == "POINT_DATA" else cell_fields
            target[name] = (3, vals)
            continue
        i += 1

    indices: list[int] = []
    for poly in raw_polys:
        v0 = poly[0]
        for k in range(1, len(poly) - 1):
            indices.extend([v0, poly[k], poly[k + 1]])

    merged_fields: dict[str, tuple[int, list[float]]] = dict(point_fields)
    if cell_fields and n_points > 0 and raw_polys:
        for fname, (n_comp, cvals) in cell_fields.items():
            if fname in merged_fields:
                continue
            acc = [0.0] * (n_points * n_comp)
            counts = [0] * n_points
            for p_idx, poly in enumerate(raw_polys):
                base = p_idx * n_comp
                if base + n_comp > len(cvals):
                    break
                for v in poly:
                    if 0 <= v < n_points:
                        counts[v] += 1
                        vbase = v * n_comp
                        for c in range(n_comp):
                            acc[vbase + c] += cvals[base + c]
            for v in range(n_points):
                cnt = counts[v]
                if cnt > 1:
                    vbase = v * n_comp
                    inv = 1.0 / cnt
                    for c in range(n_comp):
                        acc[vbase + c] *= inv
            merged_fields[fname] = (n_comp, acc)

    return {
        "n_points": n_points,
        "positions_m": points,
        "indices": indices,
        "fields": merged_fields,
    }


def _pack_surface_mesh(
    parsed: dict[str, Any],
    *,
    u_inf: float,
    rho: float,
    coord_scale: float = 1000.0,
    max_triangles: int = 40_000,
) -> dict[str, Any] | None:
    positions_m: list[float] = parsed["positions_m"]
    indices: list[int] = parsed["indices"]
    n_points = parsed["n_points"]
    if n_points == 0 or len(indices) < 3:
        return None

    n_tris = len(indices) // 3
    if n_tris > max_triangles > 0:
        stride = max(1, math.ceil(n_tris / max_triangles))
        new_indices: list[int] = []
        used_map: dict[int, int] = {}
        new_pos: list[float] = []
        raw_fields: dict[str, tuple[int, list[float]]] = parsed["fields"]
        new_fields: dict[str, tuple[int, list[float]]] = {k: (nc, []) for k, (nc, _) in raw_fields.items()}
        for t in range(0, n_tris, stride):
            for k in range(3):
                old_v = indices[t * 3 + k]
                mapped = used_map.get(old_v)
                if mapped is None:
                    mapped = len(used_map)
                    used_map[old_v] = mapped
                    new_pos.extend(positions_m[old_v * 3 : old_v * 3 + 3])
                    for fname, (nc, vals) in raw_fields.items():
                        new_fields[fname][1].extend(vals[old_v * nc : old_v * nc + nc])
                new_indices.append(mapped)
        positions_m = new_pos
        indices = new_indices
        n_points = len(used_map)
        fields_raw = new_fields
    else:
        fields_raw = parsed["fields"]

    positions_mm = [round(v * coord_scale, 3) for v in positions_m]
    xs = positions_mm[0::3]
    ys = positions_mm[1::3]
    zs = positions_mm[2::3]
    bbox_min = [min(xs), min(ys), min(zs)]
    bbox_max = [max(xs), max(ys), max(zs)]

    q_dyn = 0.5 * max(u_inf, 1e-3) ** 2
    out_fields: dict[str, dict[str, Any]] = {}

    if "p" in fields_raw and fields_raw["p"][0] == 1:
        p_vals = fields_raw["p"][1]
        cp_vals = [round(v / q_dyn, 4) for v in p_vals]
        p_pa_vals = [round(v * rho, 2) for v in p_vals]
        out_fields["cp"] = {
            "label": "Pressure coefficient (Cp)",
            "unit": "-",
            "min": min(cp_vals),
            "max": max(cp_vals),
            "values": cp_vals,
        }
        out_fields["p_pa"] = {
            "label": "Static pressure",
            "unit": "Pa",
            "min": min(p_pa_vals),
            "max": max(p_pa_vals),
            "values": p_pa_vals,
        }

    if "U" in fields_raw and fields_raw["U"][0] == 3:
        u_vec = fields_raw["U"][1]
        u_mag = [
            round(math.sqrt(u_vec[i] ** 2 + u_vec[i + 1] ** 2 + u_vec[i + 2] ** 2), 3)
            for i in range(0, len(u_vec) - 2, 3)
        ]
        if u_mag:
            out_fields["u_mag_ms"] = {
                "label": "Velocity magnitude |U|",
                "unit": "m/s",
                "min": min(u_mag),
                "max": max(u_mag),
                "values": u_mag,
            }

    if "wallShearStress" in fields_raw and fields_raw["wallShearStress"][0] == 3:
        wss_vec = fields_raw["wallShearStress"][1]
        wss_mag = [
            round(rho * math.sqrt(wss_vec[i] ** 2 + wss_vec[i + 1] ** 2 + wss_vec[i + 2] ** 2), 4)
            for i in range(0, len(wss_vec) - 2, 3)
        ]
        if wss_mag:
            out_fields["wss_pa"] = {
                "label": "Wall shear stress",
                "unit": "Pa",
                "min": min(wss_mag),
                "max": max(wss_mag),
                "values": wss_mag,
            }

    return {
        "vertex_count": n_points,
        "triangle_count": len(indices) // 3,
        "positions": positions_mm,
        "indices": indices,
        "bbox_min": bbox_min,
        "bbox_max": bbox_max,
        "fields": out_fields,
    }


def parse_xml_vtp_polydata(vtp_path: Path) -> dict[str, Any]:
    """Parse an ASCII XML VTK PolyData (`.vtp`) file emitted by OpenFOAM v2406 `vtp` surfaceFormat."""
    tree = ET.parse(vtp_path)
    root = tree.getroot()
    piece = root.find(".//Piece")
    if piece is None:
        raise ValueError(f"Missing <Piece> element in VTP file: {vtp_path}")

    n_points = int(piece.attrib.get("NumberOfPoints", "0"))
    pts_el = piece.find("./Points/DataArray")
    if pts_el is None or pts_el.attrib.get("format", "ascii").lower() != "ascii":
        raise ValueError(f"Only ASCII VTP DataArray is supported: {vtp_path}")
    positions_m = [float(x) for x in (pts_el.text or "").split()]

    conn_el = piece.find("./Polys/DataArray[@Name='connectivity']")
    off_el = piece.find("./Polys/DataArray[@Name='offsets']")
    raw_polys: list[list[int]] = []
    if conn_el is not None and off_el is not None:
        conn = [int(x) for x in (conn_el.text or "").split()]
        offs = [int(x) for x in (off_el.text or "").split()]
        prev = 0
        for end in offs:
            poly = conn[prev:end]
            prev = end
            if len(poly) >= 3:
                raw_polys.append(poly)

    indices: list[int] = []
    for poly in raw_polys:
        v0 = poly[0]
        for k in range(1, len(poly) - 1):
            indices.extend([v0, poly[k], poly[k + 1]])

    point_fields: dict[str, tuple[int, list[float]]] = {}
    for da in piece.findall("./PointData/DataArray"):
        if da.attrib.get("format", "ascii").lower() != "ascii":
            continue
        name = da.attrib.get("Name", "")
        n_comp = int(da.attrib.get("NumberOfComponents", "1"))
        vals = [float(x) for x in (da.text or "").split()]
        if name and vals:
            point_fields[name] = (n_comp, vals)

    cell_fields: dict[str, tuple[int, list[float]]] = {}
    for da in piece.findall("./CellData/DataArray"):
        if da.attrib.get("format", "ascii").lower() != "ascii":
            continue
        name = da.attrib.get("Name", "")
        n_comp = int(da.attrib.get("NumberOfComponents", "1"))
        vals = [float(x) for x in (da.text or "").split()]
        if name and vals:
            cell_fields[name] = (n_comp, vals)

    merged_fields: dict[str, tuple[int, list[float]]] = dict(point_fields)
    if cell_fields and n_points > 0 and raw_polys:
        for fname, (n_comp, cvals) in cell_fields.items():
            if fname in merged_fields:
                continue
            acc = [0.0] * (n_points * n_comp)
            counts = [0] * n_points
            for p_idx, poly in enumerate(raw_polys):
                base = p_idx * n_comp
                if base + n_comp > len(cvals):
                    break
                for v in poly:
                    if 0 <= v < n_points:
                        counts[v] += 1
                        vbase = v * n_comp
                        for c in range(n_comp):
                            acc[vbase + c] += cvals[base + c]
            for v in range(n_points):
                cnt = counts[v]
                if cnt > 1:
                    inv = 1.0 / cnt
                    vbase = v * n_comp
                    for c in range(n_comp):
                        acc[vbase + c] *= inv
            merged_fields[fname] = (n_comp, acc)

    return {
        "n_points": n_points,
        "positions_m": positions_m,
        "indices": indices,
        "fields": merged_fields,
    }


def extract_surface_field_bundle(
    case_dir: Path,
    *,
    u_inf: float = 35.0,
    rho: float = 1.225,
    max_triangles: int = 40_000,
) -> dict[str, Any] | None:
    """Discover OpenFOAM `postProcessing/*/latestTime/*.{vtk,vtp}` surfaces & cutting planes and bundle them."""
    post = case_dir / "postProcessing"
    if not post.is_dir():
        return None

    vtk_files = sorted(list(post.glob("*/*/*.vtk")) + list(post.glob("*/*/*.vtp")))
    if not vtk_files:
        return None

    by_func: dict[Path, list[Path]] = {}
    for vf in vtk_files:
        func_dir = vf.parent.parent
        by_func.setdefault(func_dir, []).append(vf)

    latest_vtks: list[Path] = []
    for files in by_func.values():
        def _time_key(p: Path) -> float:
            try:
                return float(p.parent.name)
            except ValueError:
                return -1.0

        max_t = max(_time_key(p) for p in files)
        latest_vtks.extend(p for p in files if _time_key(p) == max_t)

    surface_mesh: dict[str, Any] | None = None
    slices: list[dict[str, Any]] = []

    for vf in sorted(latest_vtks):
        try:
            parsed = (
                parse_xml_vtp_polydata(vf)
                if vf.suffix.lower() == ".vtp"
                else parse_legacy_vtk_polydata(vf)
            )
            packed = _pack_surface_mesh(
                parsed, u_inf=u_inf, rho=rho, max_triangles=max_triangles
            )
        except (OSError, ValueError, ET.ParseError):
            continue
        if packed is None or not packed["fields"]:
            continue
        stem = vf.stem
        low = stem.lower()
        if "slice" in low or "plane" in low or "centerline" in low or "wake" in low:
            slices.append({"name": stem, **packed})
        elif surface_mesh is None or packed["triangle_count"] > surface_mesh["triangle_count"]:
            surface_mesh = {"name": stem, **packed}

    if surface_mesh is None and not slices:
        return None

    return {
        "format": "talos.surface_field.v1",
        "units": "mm",
        "freestream_ms": u_inf,
        "air_density_kg_m3": rho,
        "surface": surface_mesh,
        "slices": slices,
    }


