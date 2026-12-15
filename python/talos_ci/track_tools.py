"""Custom track parsers converting GPS CSV, XY CSV, MoTeC/OptimumLap distance+curvature CSV, and GPX into `TrackSpec` JSON."""

from __future__ import annotations

import csv
import io
import json
import math
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any

import yaml

WGS84_R_M = 6_378_137.0


def latlon_to_local_xy(coords: list[tuple[float, float]]) -> list[list[float]]:
    """Convert WGS84 `(lat_deg, lon_deg)` waypoints to local tangent-plane ENU `(x_m, y_m)`."""
    if not coords:
        return []
    lat0, lon0 = coords[0]
    cos_lat0 = math.cos(math.radians(lat0))
    out: list[list[float]] = []
    for lat, lon in coords:
        x_m = math.radians(lon - lon0) * WGS84_R_M * cos_lat0
        y_m = math.radians(lat - lat0) * WGS84_R_M
        out.append([round(x_m, 4), round(y_m, 4)])
    return out


def parse_gpx_to_track_spec(
    raw_text: str,
    *,
    name: str = "custom_gpx",
    closed_loop: bool = True,
    step_m: float = 2.0,
) -> dict[str, Any]:
    """Parse a GPX XML file (`<trkpt lat="..." lon="...">`) into a `talos-lapsim` `TrackSpec`."""
    root = ET.fromstring(raw_text)
    coords: list[tuple[float, float]] = []
    for elem in root.iter():
        tag = elem.tag.split("}", 1)[-1].lower()
        if tag in {"trkpt", "rtept", "wpt"}:
            lat_s = elem.attrib.get("lat")
            lon_s = elem.attrib.get("lon")
            if lat_s is not None and lon_s is not None:
                coords.append((float(lat_s), float(lon_s)))
    if len(coords) < 4:
        raise ValueError("GPX track must contain at least 4 trackpoints.")
    waypoints = latlon_to_local_xy(coords)
    return {
        "name": name,
        "category": "custom",
        "source": "gpx_import",
        "closed_loop": closed_loop,
        "standing_start": not closed_loop,
        "step_m": step_m,
        "smoothing_window_m": 6.0,
        "waypoints": waypoints,
    }


def parse_csv_to_track_spec(
    raw_text: str,
    *,
    name: str = "custom_csv",
    closed_loop: bool = True,
    step_m: float = 2.0,
) -> dict[str, Any]:
    """Parse GPS `(lat, lon)`, metric `(x_m, y_m)`, or OptimumLap/MoTeC `(distance_m, curvature|radius_m)` CSV."""
    reader = csv.DictReader(io.StringIO(raw_text.strip()))
    if not reader.fieldnames:
        raise ValueError("CSV track file requires a header row.")
    headers = {h.strip().lower(): h for h in reader.fieldnames if h}
    rows = [r for r in reader if any((v or "").strip() for v in r.values())]
    if len(rows) < 2:
        raise ValueError("CSV track file must contain at least 2 data rows.")

    def _find(*names: str) -> str | None:
        for n in names:
            if n in headers:
                return headers[n]
        return None

    lat_col = _find("lat", "latitude", "gps_lat")
    lon_col = _find("lon", "lng", "longitude", "gps_lon")
    if lat_col and lon_col:
        coords = [(float(r[lat_col]), float(r[lon_col])) for r in rows]
        if len(coords) < 4:
            raise ValueError("GPS waypoint CSV requires at least 4 rows.")
        return {
            "name": name,
            "category": "custom",
            "source": "csv_gps_import",
            "closed_loop": closed_loop,
            "standing_start": not closed_loop,
            "step_m": step_m,
            "smoothing_window_m": 6.0,
            "waypoints": latlon_to_local_xy(coords),
        }

    x_col = _find("x_m", "x", "east_m", "pos_x")
    y_col = _find("y_m", "y", "north_m", "pos_y")
    if x_col and y_col:
        waypoints = [[round(float(r[x_col]), 4), round(float(r[y_col]), 4)] for r in rows]
        if len(waypoints) < 4:
            raise ValueError("XY waypoint CSV requires at least 4 rows.")
        return {
            "name": name,
            "category": "custom",
            "source": "csv_xy_import",
            "closed_loop": closed_loop,
            "standing_start": not closed_loop,
            "step_m": step_m,
            "smoothing_window_m": 6.0,
            "waypoints": waypoints,
        }

    s_col = _find("s_m", "distance_m", "dist_m", "distance")
    k_col = _find("kappa", "kappa_1_per_m", "curvature", "curvature_1_per_m")
    r_col = _find("radius_m", "radius", "corner_radius_m")
    if s_col and (k_col or r_col):
        samples: list[dict[str, float]] = []
        x_acc = 0.0
        y_acc = 0.0
        psi = 0.0
        prev_s: float | None = None
        for r in rows:
            s_val = float(r[s_col])
            if k_col:
                kappa = float(r[k_col])
            else:
                rad = float(r[r_col])  # type: ignore[index]
                kappa = 0.0 if abs(rad) < 1e-6 or abs(rad) > 1e6 else (1.0 / rad)
            if prev_s is not None:
                ds = max(0.0, s_val - prev_s)
                psi += kappa * ds
                x_acc += ds * math.cos(psi)
                y_acc += ds * math.sin(psi)
            prev_s = s_val
            samples.append(
                {
                    "s_m": round(s_val, 4),
                    "x_m": round(x_acc, 4),
                    "y_m": round(y_acc, 4),
                    "kappa_1_per_m": round(kappa, 6),
                    "banking_rad": 0.0,
                    "grade_rad": 0.0,
                }
            )
        return {
            "name": name,
            "category": "custom",
            "source": "csv_curvature_import",
            "closed_loop": closed_loop,
            "standing_start": not closed_loop,
            "step_m": step_m,
            "samples": samples,
        }

    raise ValueError(
        "Unsupported CSV headers. Expected (lat,lon), (x_m,y_m), or (distance_m,kappa|radius_m)."
    )


def load_track_spec(
    raw_bytes: bytes,
    filename: str,
    *,
    name: str | None = None,
    closed_loop: bool = True,
) -> dict[str, Any]:
    """Load JSON, YAML, CSV, or GPX track content into a validated `TrackSpec` dict."""
    ext = Path(filename).suffix.lower()
    stem = name or Path(filename).stem or "custom_track"
    text = raw_bytes.decode("utf-8", errors="replace")
    if ext == ".json":
        obj = json.loads(text)
        if not isinstance(obj, dict):
            raise ValueError("Track JSON must be an object.")
        obj.setdefault("name", stem)
        obj.setdefault("category", "custom")
        return obj
    if ext in {".yaml", ".yml"}:
        obj = yaml.safe_load(text)
        if not isinstance(obj, dict):
            raise ValueError("Track YAML must be an object.")
        obj.setdefault("name", stem)
        obj.setdefault("category", "custom")
        return obj
    if ext == ".gpx":
        return parse_gpx_to_track_spec(text, name=stem, closed_loop=closed_loop)
    if ext == ".csv":
        return parse_csv_to_track_spec(text, name=stem, closed_loop=closed_loop)
    raise ValueError(f"Unsupported track file extension: {ext} (use .json, .yaml, .csv, or .gpx)")
