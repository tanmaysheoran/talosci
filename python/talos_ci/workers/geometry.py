"""Geometry inspector & watertight parametric multi-element motorsport wing generator.

Supports two input modes (PLAN.md §2.3):
1. Parametric Multi-Element Wing (`params/wing.yaml`): generates a closed, watertight,
   canonical binary STL (mainplane + optional slotted flap + optional endplates) ready
   for optimal `mesh-cells-v1` encoding (`aux=trivial, ord=identity`).
2. Bring-your-own CAD: copies/inspects an existing binary STL against watertightness
   and FIA/FSAE legality box envelopes.
"""

from __future__ import annotations

import json
import math
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

import numpy as np
import yaml

from talos_ci.cad_tools import is_step_path, tessellate_step_bytes
from talos_ci.stl_tools import write_binary_stl
from talos_ci.vcs import canonicalize_stl
from talos_ci.workers import WorkerContext, WorkerResult

SOLVER_NAME = "talos-geometry"
SOLVER_VERSION = "0.1.0"
SOLVER_DIGEST = "talos-geometry:v0.1.0:naca4-endplate-canon"

# Regulation bounding box rules (min_mm, max_mm) along [X (chord), Y (span), Z (height)]
LEGALITY_BOXES_MM: dict[str, dict[str, tuple[float, float]]] = {
    "fsae-2026": {
        "x": (-150.0, 750.0),
        "y": (-700.0, 700.0),  # max 1400 mm span
        "z": (50.0, 1200.0),   # max 1200 mm height above ground
    },
    "f1-2026": {
        "x": (-100.0, 600.0),
        "y": (-525.0, 525.0),  # max 1050 mm rear wing span
        "z": (450.0, 960.0),
    },
    "gt3": {
        "x": (-150.0, 650.0),
        "y": (-950.0, 950.0),  # max 1900 mm GT3 wing span
        "z": (200.0, 1350.0),
    },
}


def naca4_section_xy(
    code: str,
    n_per_side: int = 32,
    inverted: bool = True,
) -> np.ndarray:
    """Generate closed clockwise/CCW NACA 4-digit airfoil loop in unit chord `(x, z)`."""
    digits = "".join(ch for ch in str(code) if ch.isdigit())
    if len(digits) != 4:
        digits = "4415"
    m = int(digits[0]) / 100.0
    p = int(digits[1]) / 10.0
    t = int(digits[2:]) / 100.0

    # Cosine spacing for smooth leading/trailing edge resolution; avoid duplicate LE/TE points
    beta = np.linspace(0.0, math.pi, n_per_side + 1)
    x = 0.5 * (1.0 - np.cos(beta))

    # Closed trailing edge (-0.1036 instead of -0.1015 ensures exact watertight TE closure!)
    yt = 5.0 * t * (
        0.2969 * np.sqrt(np.clip(x, 0.0, 1.0))
        - 0.1260 * x
        - 0.3516 * x**2
        + 0.2843 * x**3
        - 0.1036 * x**4
    )

    if m > 0.0 and 0.0 < p < 1.0:
        yc = np.where(
            x < p,
            m / (p * p) * (2.0 * p * x - x * x),
            m / ((1.0 - p) ** 2) * ((1.0 - 2.0 * p) + 2.0 * p * x - x * x),
        )
        dyc = np.where(
            x < p,
            2.0 * m / (p * p) * (p - x),
            2.0 * m / ((1.0 - p) ** 2) * (p - x),
        )
    else:
        yc = np.zeros_like(x)
        dyc = np.zeros_like(x)

    theta = np.arctan(dyc)
    xu = x - yt * np.sin(theta)
    zu = yc + yt * np.cos(theta)
    xl = x + yt * np.sin(theta)
    zl = yc - yt * np.cos(theta)

    # Exact closed loop without duplicating LE (index 0) or TE (index -1)
    # Upper surface LE -> TE (0..n), lower surface TE -> LE (n-1..1)
    xs = np.concatenate([xu, xl[-2:0:-1]])
    zs = np.concatenate([zu, zl[-2:0:-1]])

    if inverted:
        # Invert camber for motorsport downforce (suction side underneath, positive AoA = nose-down)
        zs = -zs
        # Reverse order so outward normal winding stays consistent after reflection
        xs = xs[::-1]
        zs = zs[::-1]

    return np.column_stack([xs, zs]).astype(np.float32)


def _transform_airfoil(
    unit_ring: np.ndarray,
    chord_mm: float,
    aoa_deg: float,
    x_off_mm: float,
    z_off_mm: float,
    inverted: bool = True,
) -> np.ndarray:
    """Scale, rotate by AoA (for downforce wings, positive AoA pitches trailing edge UP), and translate."""
    lx = unit_ring[:, 0] * float(chord_mm)
    lz = unit_ring[:, 1] * float(chord_mm)
    # Positive downforce AoA lifts trailing edge (+Z) around leading edge (0, 0)
    rad = math.radians(aoa_deg if inverted else -aoa_deg)
    c, s = math.cos(rad), math.sin(rad)
    rx = lx * c - lz * s + float(x_off_mm)
    rz = lx * s + lz * c + float(z_off_mm)
    return np.column_stack([rx, rz]).astype(np.float32)


def _extrude_closed_profile(
    ring_xz: np.ndarray,
    y_min: float,
    y_max: float,
    ny: int,
) -> list[tuple[np.ndarray, np.ndarray, np.ndarray]]:
    """Extrude a 2D closed loop `(x, z)` along Y with watertight closed endcaps (outward CCW)."""
    m = len(ring_xz)
    # Ensure consistent CCW orientation in (x, z) plane so extruded normals point outward
    signed_area2 = 0.0
    for i in range(m):
        j = (i + 1) % m
        signed_area2 += float(ring_xz[i, 0]) * float(ring_xz[j, 1]) - float(ring_xz[j, 0]) * float(
            ring_xz[i, 1]
        )
    if signed_area2 < 0.0:
        ring_xz = ring_xz[::-1].copy()

    ys = np.linspace(y_min, y_max, ny + 1, dtype=np.float32)
    tris: list[tuple[np.ndarray, np.ndarray, np.ndarray]] = []

    for iy in range(ny):
        ya = float(ys[iy])
        yb = float(ys[iy + 1])
        for ip in range(m):
            ip_n = (ip + 1) % m
            a0 = np.array([ring_xz[ip, 0], ya, ring_xz[ip, 1]], dtype=np.float32)
            a1 = np.array([ring_xz[ip_n, 0], ya, ring_xz[ip_n, 1]], dtype=np.float32)
            b0 = np.array([ring_xz[ip, 0], yb, ring_xz[ip, 1]], dtype=np.float32)
            b1 = np.array([ring_xz[ip_n, 0], yb, ring_xz[ip_n, 1]], dtype=np.float32)
            tris.append((a0, a1, b0))
            tris.append((a1, b1, b0))

    cx = float(np.mean(ring_xz[:, 0]))
    cz = float(np.mean(ring_xz[:, 1]))
    cap_l = np.array([cx, y_min, cz], dtype=np.float32)
    cap_r = np.array([cx, y_max, cz], dtype=np.float32)
    for ip in range(m):
        ip_n = (ip + 1) % m
        l0 = np.array([ring_xz[ip, 0], y_min, ring_xz[ip, 1]], dtype=np.float32)
        l1 = np.array([ring_xz[ip_n, 0], y_min, ring_xz[ip_n, 1]], dtype=np.float32)
        r0 = np.array([ring_xz[ip, 0], y_max, ring_xz[ip, 1]], dtype=np.float32)
        r1 = np.array([ring_xz[ip_n, 0], y_max, ring_xz[ip_n, 1]], dtype=np.float32)
        tris.append((cap_l, l1, l0))
        tris.append((cap_r, r0, r1))

    return tris


def _box_triangles(
    xmin: float,
    xmax: float,
    ymin: float,
    ymax: float,
    zmin: float,
    zmax: float,
) -> list[tuple[np.ndarray, np.ndarray, np.ndarray]]:
    """Build a watertight 12-triangle closed box (used for wing endplates)."""
    v = [
        np.array([xmin, ymin, zmin], dtype=np.float32),
        np.array([xmax, ymin, zmin], dtype=np.float32),
        np.array([xmax, ymax, zmin], dtype=np.float32),
        np.array([xmin, ymax, zmin], dtype=np.float32),
        np.array([xmin, ymin, zmax], dtype=np.float32),
        np.array([xmax, ymin, zmax], dtype=np.float32),
        np.array([xmax, ymax, zmax], dtype=np.float32),
        np.array([xmin, ymax, zmax], dtype=np.float32),
    ]
    faces = [
        (0, 2, 1), (0, 3, 2),  # -Z
        (4, 5, 6), (4, 6, 7),  # +Z
        (0, 1, 5), (0, 5, 4),  # -Y
        (2, 3, 7), (2, 7, 6),  # +Y
        (0, 4, 7), (0, 7, 3),  # -X
        (1, 2, 6), (1, 6, 5),  # +X
    ]
    return [(v[a], v[b], v[c]) for a, b, c in faces]


def generate_multi_element_wing_stl(spec: dict[str, Any], out_path: Path) -> dict[str, Any]:
    """Generate a canonical watertight multi-element wing STL from `wing.yaml` spec."""
    main_cfg = spec.get("mainplane", {})
    flap_cfg = spec.get("flap", {})
    ep_cfg = spec.get("endplates", {})
    mesh_cfg = spec.get("mesh", {})

    span_mm = float(spec.get("span_mm", main_cfg.get("span_mm", 1100.0)))
    inverted = bool(spec.get("inverted", True))
    span_segs = int(mesh_cfg.get("span_segs", 48))
    chord_segs = int(mesh_cfg.get("chord_segs", 28))

    main_code = str(main_cfg.get("airfoil", "4415"))
    main_chord = float(main_cfg.get("chord_mm", 280.0))
    main_aoa = float(main_cfg.get("aoa_deg", 6.0))
    x0 = float(main_cfg.get("x_offset_mm", 0.0))
    z0 = float(main_cfg.get("z_offset_mm", 620.0))

    main_unit = naca4_section_xy(main_code, n_per_side=chord_segs, inverted=inverted)
    main_ring = _transform_airfoil(main_unit, main_chord, main_aoa, x0, z0, inverted=inverted)

    half_span = 0.5 * span_mm
    tris = _extrude_closed_profile(main_ring, -half_span, half_span, span_segs)

    has_flap = bool(flap_cfg.get("enabled", True)) and bool(flap_cfg)
    flap_chord = 0.0
    if has_flap:
        flap_code = str(flap_cfg.get("airfoil", "4412"))
        flap_chord = float(flap_cfg.get("chord_mm", 150.0))
        flap_aoa = float(flap_cfg.get("aoa_deg", 22.0))
        slot_gap = float(flap_cfg.get("slot_gap_mm", 14.0))
        overlap = float(flap_cfg.get("overlap_mm", 18.0))

        # Place flap leading edge relative to mainplane trailing edge
        te_rad = math.radians(main_aoa if inverted else -main_aoa)
        te_x = x0 + main_chord * math.cos(te_rad)
        te_z = z0 + main_chord * math.sin(te_rad)
        flap_x0 = te_x - overlap
        flap_z0 = te_z + slot_gap + 0.04 * main_chord

        flap_unit = naca4_section_xy(
            flap_code, n_per_side=max(16, chord_segs // 2), inverted=inverted
        )
        flap_ring = _transform_airfoil(
            flap_unit, flap_chord, flap_aoa, flap_x0, flap_z0, inverted=inverted
        )
        tris.extend(_extrude_closed_profile(flap_ring, -half_span, half_span, span_segs))

    # Optional closed watertight endplates (offset 2mm outside wingtips so surfaces stay disjoint & manifold)
    has_endplates = bool(ep_cfg.get("enabled", True))
    if has_endplates:
        ep_thick = float(ep_cfg.get("thickness_mm", 6.0))
        ep_height = float(ep_cfg.get("height_mm", 260.0))
        ep_length = float(ep_cfg.get("length_mm", main_chord + flap_chord + 40.0))
        ep_xmin = x0 - 20.0
        ep_xmax = ep_xmin + ep_length
        ep_zmin = z0 - 0.35 * ep_height
        ep_zmax = ep_zmin + ep_height
        gap = 1.0
        # Left endplate (-Y) and Right endplate (+Y)
        tris.extend(
            _box_triangles(
                ep_xmin, ep_xmax, -half_span - gap - ep_thick, -half_span - gap, ep_zmin, ep_zmax
            )
        )
        tris.extend(
            _box_triangles(
                ep_xmin, ep_xmax, half_span + gap, half_span + gap + ep_thick, ep_zmin, ep_zmax
            )
        )

    tmp_raw = out_path.with_suffix(".raw.stl")
    write_binary_stl(tmp_raw, tris, header_text="talos-multi-element-wing")
    # Canonicalize via Rust so mesh-cells-v1 hits aux=trivial & ord=identity!
    canonicalize_stl(tmp_raw, out_path)
    tmp_raw.unlink(missing_ok=True)

    return {
        "mode": "parametric_multi_element_wing",
        "span_mm": span_mm,
        "main_chord_mm": main_chord,
        "flap_chord_mm": flap_chord,
        "has_flap": has_flap,
        "has_endplates": has_endplates,
        "generated_triangles": len(tris),
    }


def resolve_regulation_rules(
    regulation_profile: str,
    custom_rules: dict[str, Any] | None = None,
) -> dict[str, Any] | None:
    """Merge built-in regulation boxes with optional custom `talos.yaml` `project.regulations` overrides."""
    base_name = regulation_profile
    if custom_rules and custom_rules.get("extends"):
        base_name = str(custom_rules["extends"])
    base_box = LEGALITY_BOXES_MM.get(base_name)
    merged_box: dict[str, tuple[float, float]] | None = (
        {k: (float(v[0]), float(v[1])) for k, v in base_box.items()} if base_box else None
    )
    if custom_rules and isinstance(custom_rules.get("box_mm"), dict):
        merged_box = dict(merged_box or {})
        for axis in ("x", "y", "z"):
            if axis in custom_rules["box_mm"]:
                pair = custom_rules["box_mm"][axis]
                merged_box[axis] = (float(pair[0]), float(pair[1]))
        if not all(a in merged_box for a in ("x", "y", "z")):
            merged_box = None

    if merged_box is None and not custom_rules:
        return None

    keepouts: list[dict[str, Any]] = []
    if custom_rules and isinstance(custom_rules.get("keepout_boxes_mm"), list):
        for ko in custom_rules["keepout_boxes_mm"]:
            if isinstance(ko, dict) and all(a in ko for a in ("x", "y", "z")):
                keepouts.append(
                    {
                        "name": str(ko.get("name") or "keepout"),
                        "x": [float(ko["x"][0]), float(ko["x"][1])],
                        "y": [float(ko["y"][0]), float(ko["y"][1])],
                        "z": [float(ko["z"][0]), float(ko["z"][1])],
                    }
                )

    return {
        "regulation_profile": regulation_profile,
        "box_mm": merged_box,
        "keepout_boxes_mm": keepouts,
        "max_frontal_area_m2": (
            float(custom_rules["max_frontal_area_m2"])
            if custom_rules and custom_rules.get("max_frontal_area_m2") is not None
            else None
        ),
        "min_ground_clearance_mm": (
            float(custom_rules["min_ground_clearance_mm"])
            if custom_rules and custom_rules.get("min_ground_clearance_mm") is not None
            else None
        ),
    }


def _boxes_overlap(
    a_min: list[float],
    a_max: list[float],
    ko: dict[str, Any],
    tol: float = 1e-3,
) -> bool:
    return (
        a_min[0] < ko["x"][1] - tol
        and a_max[0] > ko["x"][0] + tol
        and a_min[1] < ko["y"][1] - tol
        and a_max[1] > ko["y"][0] + tol
        and a_min[2] < ko["z"][1] - tol
        and a_max[2] > ko["z"][0] + tol
    )


def check_legality_box(
    bbox_min_mm: list[float],
    bbox_max_mm: list[float],
    regulation_profile: str,
    *,
    custom_rules: dict[str, Any] | None = None,
    frontal_area_m2: float | None = None,
) -> list[str]:
    """Check 3D bounding box against built-in or custom `talos.yaml` regulation rules."""
    resolved = resolve_regulation_rules(regulation_profile, custom_rules)
    if resolved is None:
        resolved = resolve_regulation_rules("fsae-2026")
    assert resolved is not None
    violations: list[str] = []
    box = resolved.get("box_mm")
    if box:
        for axis_name, idx in (("x", 0), ("y", 1), ("z", 2)):
            lo, hi = box[axis_name]
            if bbox_min_mm[idx] < lo - 1e-3:
                violations.append(
                    f"{axis_name}_min {bbox_min_mm[idx]:.2f} mm < limit {lo:.2f} mm ({regulation_profile})"
                )
            if bbox_max_mm[idx] > hi + 1e-3:
                violations.append(
                    f"{axis_name}_max {bbox_max_mm[idx]:.2f} mm > limit {hi:.2f} mm ({regulation_profile})"
                )
    for ko in resolved.get("keepout_boxes_mm", []):
        if _boxes_overlap(bbox_min_mm, bbox_max_mm, ko):
            violations.append(f"Geometry intersects keep-out zone '{ko['name']}' ({regulation_profile})")
    min_gc = resolved.get("min_ground_clearance_mm")
    if min_gc is not None and bbox_min_mm[2] < min_gc - 1e-3:
        violations.append(
            f"Ground clearance z_min {bbox_min_mm[2]:.2f} mm < minimum {min_gc:.2f} mm ({regulation_profile})"
        )
    max_fa = resolved.get("max_frontal_area_m2")
    if max_fa is not None and frontal_area_m2 is not None and frontal_area_m2 > max_fa + 1e-6:
        violations.append(
            f"Frontal area {frontal_area_m2:.4f} m² > max {max_fa:.4f} m² ({regulation_profile})"
        )
    return violations


def legality_margins(
    bbox_min_mm: list[float],
    bbox_max_mm: list[float],
    regulation_profile: str,
    *,
    custom_rules: dict[str, Any] | None = None,
    frontal_area_m2: float | None = None,
) -> dict[str, Any]:
    """Return legality box limits, keep-out zones, signed margins (mm), and violations."""
    resolved = resolve_regulation_rules(regulation_profile, custom_rules)
    if resolved is None or not resolved.get("box_mm"):
        return {
            "known": False,
            "regulation_profile": regulation_profile,
            "legality_box_mm": None,
            "keepout_boxes_mm": [],
            "margins_mm": None,
            "violations": [],
            "compliant": None,
        }
    box = resolved["box_mm"]
    margins: dict[str, dict[str, float]] = {}
    for axis_name, idx in (("x", 0), ("y", 1), ("z", 2)):
        lo, hi = box[axis_name]
        margins[axis_name] = {
            "min_margin_mm": round(float(bbox_min_mm[idx]) - lo, 3),
            "max_margin_mm": round(hi - float(bbox_max_mm[idx]), 3),
        }
    violations = check_legality_box(
        bbox_min_mm,
        bbox_max_mm,
        regulation_profile,
        custom_rules=custom_rules,
        frontal_area_m2=frontal_area_m2,
    )
    return {
        "known": True,
        "regulation_profile": regulation_profile,
        "legality_box_mm": {k: [v[0], v[1]] for k, v in box.items()},
        "keepout_boxes_mm": resolved.get("keepout_boxes_mm", []),
        "margins_mm": margins,
        "violations": violations,
        "compliant": len(violations) == 0,
    }


def run_geometry_worker(ctx: WorkerContext) -> WorkerResult:
    """Execute the `geometry` pipeline stage."""
    spec_path = ctx.inputs.get("spec")
    cad_path = ctx.inputs.get("cad") or ctx.inputs.get("mesh")
    mesh_out = ctx.outputs.get("mesh")
    report_out = ctx.outputs.get("report")

    if mesh_out is None:
        raise ValueError("geometry stage requires a 'mesh' output path")
    mesh_out.parent.mkdir(parents=True, exist_ok=True)

    gen_info: dict[str, Any]
    if spec_path is not None and spec_path.suffix.lower() in (".yaml", ".yml", ".json"):
        spec = yaml.safe_load(spec_path.read_text()) or {}
        if "cad_file" in spec:
            src = (ctx.repo_root / spec["cad_file"]).resolve()
            if not src.is_relative_to(ctx.repo_root) or src.is_relative_to(ctx.repo_root / ".talos"):
                raise ValueError("cad_file must be within the project workspace.")
            if is_step_path(str(src)):
                q = str(spec.get("tessellation_quality", ctx.params.get("tessellation_quality", "standard")))
                with TemporaryDirectory(prefix="talos-step-") as tmp_dir:
                    manifest = tessellate_step_bytes(src.read_bytes(), Path(tmp_dir), filename=src.name, quality=q)
                    shutil.copy2(Path(tmp_dir) / "combined.stl", mesh_out)
                gen_info = {
                    "mode": "step_cad_tessellation",
                    "source": str(spec["cad_file"]),
                    "quality": q,
                    "parts": manifest.get("parts", []),
                }
            else:
                shutil.copy2(src, mesh_out)
                gen_info = {"mode": "bring_your_own_cad", "source": str(spec["cad_file"])}
        else:
            gen_info = generate_multi_element_wing_stl(spec, mesh_out)
    elif cad_path is not None:
        if is_step_path(str(cad_path)):
            q = str(ctx.params.get("tessellation_quality", "standard"))
            with TemporaryDirectory(prefix="talos-step-") as tmp_dir:
                manifest = tessellate_step_bytes(cad_path.read_bytes(), Path(tmp_dir), filename=cad_path.name, quality=q)
                shutil.copy2(Path(tmp_dir) / "combined.stl", mesh_out)
            gen_info = {
                "mode": "step_cad_tessellation",
                "source": str(cad_path),
                "quality": q,
                "parts": manifest.get("parts", []),
            }
        else:
            shutil.copy2(cad_path, mesh_out)
            gen_info = {"mode": "bring_your_own_cad", "source": str(cad_path)}
    else:
        raise ValueError("geometry stage requires either a 'spec' YAML or a 'cad'/'mesh' STL/STEP input")

    # Ingest generated STL via Rust core so we get exact Rust semantic_meta!
    rel_mesh = str(mesh_out.resolve().relative_to(ctx.repo_root.resolve()))
    ingested = ctx.repo.ingest_file(rel_mesh)
    artifact = ctx.repo.get_artifact(ingested["artifact_id"])
    sem = artifact.get("semantic_meta") or {}

    bbox_min = sem.get("bbox_min_mm", [0.0, 0.0, 0.0])
    bbox_max = sem.get("bbox_max_mm", [0.0, 0.0, 0.0])
    custom_rules = ctx.params.get("_project_regulations") if isinstance(ctx.params.get("_project_regulations"), dict) else None
    frontal_area = float(sem.get("frontal_area_m2", 0.0))
    leg = legality_margins(
        bbox_min,
        bbox_max,
        ctx.regulation_profile,
        custom_rules=custom_rules,
        frontal_area_m2=frontal_area,
    )
    violations = check_legality_box(
        bbox_min,
        bbox_max,
        ctx.regulation_profile,
        custom_rules=custom_rules,
        frontal_area_m2=frontal_area,
    )

    metrics = {
        "watertight": bool(sem.get("watertight", False)),
        "legality_violations": len(violations),
        "triangle_count": int(sem.get("triangle_count", 0)),
        "vertex_count": int(sem.get("vertex_count", 0)),
        "frontal_area_m2": float(sem.get("frontal_area_m2", 0.0)),
        "volume_cm3": float(sem.get("volume_cm3", 0.0)),
        "surface_area_mm2": float(sem.get("surface_area_mm2", 0.0)),
        "span_mm": round(float(bbox_max[1] - bbox_min[1]), 3),
        "chord_envelope_mm": round(float(bbox_max[0] - bbox_min[0]), 3),
        "height_envelope_mm": round(float(bbox_max[2] - bbox_min[2]), 3),
        "encoding": ingested["encoding"],
    }

    if report_out is not None:
        report_out.parent.mkdir(parents=True, exist_ok=True)
        report_payload = {
            "regulation_profile": ctx.regulation_profile,
            "generation": gen_info,
            "semantic_meta": sem,
            "legality_box_mm": leg.get("legality_box_mm")
            or LEGALITY_BOXES_MM.get(ctx.regulation_profile, LEGALITY_BOXES_MM["fsae-2026"]),
            "keepout_boxes_mm": leg.get("keepout_boxes_mm", []),
            "violations": violations,
            "metrics": metrics,
        }
        report_out.write_text(json.dumps(report_payload, indent=2) + "\n")

    return WorkerResult(
        metrics=metrics,
        solver_name=SOLVER_NAME,
        solver_version=SOLVER_VERSION,
        solver_digest=SOLVER_DIGEST,
        mesh_cells=int(sem.get("triangle_count", 0)),
        atr_units=0.005,
    )
