"""First-class CAD STEP/IGES tessellation, assembly part extraction, and content-addressed disk cache."""

from __future__ import annotations

import importlib.util
import json
import re
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

import numpy as np

from talos_ci._optional import install_hint
from talos_ci.cad_preview import (
    cache_digests,
    cache_name,
    load_cad_glb,
    source_parts,
    stl_preview,
    write_colored_stl,
)
from talos_ci.stl_tools import stl_bbox, write_binary_stl_arrays
from talos_ci.vcs import TalosRepository, canonicalize_stl

STEP_EXTENSIONS = frozenset({".step", ".stp", ".p21", ".iges", ".igs"})

TESSELLATION_PRESETS: dict[str, tuple[float, float]] = {
    "draft": (1.0, 0.5),
    "standard": (0.25, 0.25),
    "fine": (0.05, 0.1),
}

_SAFE_PART = re.compile(r"[^a-zA-Z0-9_.-]+")


def is_step_path(path: str) -> bool:
    return Path(path).suffix.lower() in STEP_EXTENSIONS


def cad_capabilities() -> dict[str, Any]:
    """Probe whether optional STEP/IGES tessellation (`cascadio` + `trimesh`) is installed."""
    has_cascadio = importlib.util.find_spec("cascadio") is not None
    has_trimesh = importlib.util.find_spec("trimesh") is not None
    if has_cascadio and has_trimesh:
        return {
            "step_enabled": True,
            "backend": "cascadio",
            "extensions": sorted(STEP_EXTENSIONS),
            "qualities": list(TESSELLATION_PRESETS.keys()),
        }
    return {
        "step_enabled": False,
        "backend": None,
        "extensions": [],
        "qualities": [],
        "reason": "STEP and IGES files need the 'cad' component.\n" + install_hint("cad"),
    }


def _safe_part_filename(name: str, index: int) -> str:
    cleaned = _SAFE_PART.sub("_", name).strip("_.")
    return cleaned[:48] if cleaned else f"part_{index}"


def _file_type_for_name(name: str) -> str:
    ext = Path(name).suffix.lower()
    if ext in {".iges", ".igs"}:
        return "iges"
    return "step"


def tessellate_step_bytes(
    data: bytes,
    out_dir: Path,
    *,
    filename: str = "model.step",
    quality: str = "standard",
    unit_scale_to_mm: float = 1000.0,
) -> dict[str, Any]:
    """Tessellate raw STEP/IGES bytes into a canonical binary STL + per-part STLs + `parts.json`.

    Note: OpenCASCADE's glTF writer (`cascadio`) converts CAD lengths into SI meters per the glTF
    specification while preserving CAD Z-up orientation. Scaling vertices by `unit_scale_to_mm=1000.0`
    restores exact millimeter coordinates matching TalosCI legality boxes and STL previews.
    """
    cap = cad_capabilities()
    if not cap["step_enabled"]:
        raise RuntimeError(cap.get("reason") or "STEP CAD tessellation backend is not installed.")

    import cascadio

    q_key = quality if quality in TESSELLATION_PRESETS else "standard"
    tol_linear, tol_angular = TESSELLATION_PRESETS[q_key]
    file_type = _file_type_for_name(filename)

    glb_bytes = cascadio.load(
        data,
        file_type=file_type,
        tol_linear=tol_linear,
        tol_angular=tol_angular,
        merge_primitives=True,
        use_parallel=True,
    )
    if not glb_bytes:
        raise ValueError(f"OpenCASCADE returned empty geometry while tessellating {filename}.")

    loaded = load_cad_glb(glb_bytes)

    parts_dir = out_dir / "parts"
    parts_dir.mkdir(parents=True, exist_ok=True)

    extracted_parts = source_parts(loaded, Path(filename).stem or "body")
    if not extracted_parts:
        raise ValueError(f"No solid or surface triangles were extracted from {filename}.")

    all_v0: list[np.ndarray] = []
    all_v1: list[np.ndarray] = []
    all_v2: list[np.ndarray] = []
    all_colors: list[np.ndarray] = []
    parts_meta: list[dict[str, Any]] = []
    seen_files: set[str] = set()

    for idx, (label, mesh, colors) in enumerate(extracted_parts):
        mesh.apply_scale(float(unit_scale_to_mm))
        mesh.merge_vertices()
        verts = np.asarray(mesh.vertices, dtype=np.float32)
        faces = np.asarray(mesh.faces, dtype=np.int64)
        if len(faces) == 0:
            continue
        if len(colors) != len(faces):
            colors = np.full((len(faces), 3), -1, dtype=np.int16)

        v0 = verts[faces[:, 0]]
        v1 = verts[faces[:, 1]]
        v2 = verts[faces[:, 2]]
        all_v0.append(v0)
        all_v1.append(v1)
        all_v2.append(v2)
        all_colors.append(colors)

        stem = _safe_part_filename(label, idx)
        while stem in seen_files:
            stem = f"{stem}_{idx}"
        seen_files.add(stem)
        part_stl = parts_dir / f"{stem}.stl"
        write_binary_stl_arrays(part_stl, v0, v1, v2, header_text=f"talos-step:{stem}")
        part_preview = f"part-previews/{stem}.preview.stl"
        if not write_colored_stl(out_dir / part_preview, v0, v1, v2, colors):
            part_preview = f"parts/{stem}.stl"

        bmin = verts.min(axis=0).tolist()
        bmax = verts.max(axis=0).tolist()
        parts_meta.append(
            {
                "id": stem,
                "name": label,
                "stl_file": f"parts/{stem}.stl",
                "preview_file": part_preview,
                "triangle_count": len(faces),
                "vertex_count": len(verts),
                "watertight": bool(mesh.is_watertight),
                "bbox_min_mm": [round(float(x), 3) for x in bmin],
                "bbox_max_mm": [round(float(x), 3) for x in bmax],
                "surface_area_mm2": round(float(getattr(mesh, "area", 0.0)), 2),
            }
        )

    if not all_v0:
        raise ValueError(f"STEP file {filename} yielded zero valid triangles.")

    comb_v0 = np.concatenate(all_v0, axis=0)
    comb_v1 = np.concatenate(all_v1, axis=0)
    comb_v2 = np.concatenate(all_v2, axis=0)

    raw_stl = out_dir / "combined.raw.stl"
    combined_stl = out_dir / "combined.stl"
    write_binary_stl_arrays(raw_stl, comb_v0, comb_v1, comb_v2, header_text="talos-step-combined")
    try:
        canonicalize_stl(raw_stl, combined_stl)
    finally:
        raw_stl.unlink(missing_ok=True)
    colored = write_colored_stl(
        out_dir / "combined.preview.stl", comb_v0, comb_v1, comb_v2, np.concatenate(all_colors)
    )

    bbox = stl_bbox(combined_stl)
    total_tris = len(comb_v0)
    manifest = {
        "format": "talos.cad_tessellation.v1",
        "source_name": filename,
        "cad_format": file_type,
        "quality": q_key,
        "tol_linear": tol_linear,
        "tol_angular": tol_angular,
        "triangle_count": total_tris,
        "part_count": len(parts_meta),
        "preview_file": "combined.preview.stl" if colored else "combined.stl",
        "bbox_min_mm": [round(float(x), 3) for x in bbox[0]] if bbox else [0.0, 0.0, 0.0],
        "bbox_max_mm": [round(float(x), 3) for x in bbox[1]] if bbox else [0.0, 0.0, 0.0],
        "parts": parts_meta,
    }
    manifest["sha256"] = cache_digests(out_dir, manifest)
    (out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return manifest


def ensure_step_cache(
    repo: TalosRepository,
    snapshot_id: str,
    rel_path: str,
    *,
    quality: str = "standard",
) -> tuple[Path, dict[str, Any]]:
    """Return `(cache_dir, manifest)` for a versioned CAD file, tessellating once per input."""
    tree = repo.snapshot_tree(snapshot_id)
    entry = next((e for e in tree["entries"] if e["path"] == rel_path), None)
    if entry is None:
        raise FileNotFoundError(f"CAD file not found at {snapshot_id}: {rel_path}")
    artifact = repo.get_artifact(entry["artifact_id"])
    content_hash = str(artifact.get("content_hash") or entry["artifact_id"])
    q_key = quality if quality in TESSELLATION_PRESETS else "standard"

    tol_linear, tol_angular = TESSELLATION_PRESETS[q_key]
    filename = Path(rel_path).name
    cache_root = repo.root / ".talos" / "workbench" / "cad-cache"
    cache_dir = cache_root / cache_name(
        content_hash,
        q_key,
        file_type=_file_type_for_name(filename),
        tol_linear=tol_linear,
        tol_angular=tol_angular,
    )
    cached = _cached_manifest(cache_dir)
    if cached is not None:
        return cache_dir, cached

    raw_bytes = repo.read_snapshot_file(snapshot_id, rel_path)
    cache_root.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix=".build-", dir=cache_root) as scratch:
        built = Path(scratch) / "entry"
        built.mkdir()
        manifest = tessellate_step_bytes(raw_bytes, built, filename=filename, quality=q_key)
        try:
            built.rename(cache_dir)
        except OSError:
            cached = _cached_manifest(cache_dir)
            if cached is not None:
                return cache_dir, cached
            shutil.rmtree(cache_dir, ignore_errors=True)
            built.rename(cache_dir)
    return cache_dir, manifest


def _cached_manifest(cache_dir: Path) -> dict[str, Any] | None:
    try:
        path = cache_dir / "manifest.json"
        if cache_dir.is_symlink() or path.is_symlink() or path.stat().st_size > 16 << 20:
            return None
        manifest = json.loads(path.read_text(encoding="utf-8"))
        if manifest["sha256"] != cache_digests(cache_dir, manifest):
            return None
        return manifest
    except (OSError, ValueError, KeyError, TypeError, AttributeError, RuntimeError):
        return None


def stl_file_to_preview_dict(stl_path: Path, *, max_triangles: int = 40_000) -> dict[str, Any]:
    """Decode a binary STL into `PreviewMeshData` JSON with the shared preview decimation."""
    return json.loads(stl_preview(stl_path, max_triangles=max_triangles).to_json())


def analyze_binary_stl_metrics(stl_path: Path) -> dict[str, Any]:
    """Compute geometric mesh metrics from a binary STL (watertightness, volume, surface/frontal area)."""
    import trimesh

    mesh = trimesh.load(str(stl_path), file_type="stl")
    if isinstance(mesh, trimesh.Scene):
        mesh = mesh.dump(concatenate=True)
    mesh.merge_vertices()
    verts = np.asarray(mesh.vertices, dtype=np.float64)
    faces = np.asarray(mesh.faces, dtype=np.int64)
    bmin = verts.min(axis=0).tolist() if len(verts) else [0.0, 0.0, 0.0]
    bmax = verts.max(axis=0).tolist() if len(verts) else [0.0, 0.0, 0.0]
    span_y_m = max(0.0, (bmax[1] - bmin[1]) * 0.001)
    height_z_m = max(0.0, (bmax[2] - bmin[2]) * 0.001)
    frontal_area_m2 = round(span_y_m * height_z_m, 5)
    vol_cm3 = (
        round(abs(float(getattr(mesh, "volume", 0.0))) / 1000.0, 3) if mesh.is_watertight else 0.0
    )
    non_finite = int(np.count_nonzero(~np.isfinite(verts)))
    return {
        "triangle_count": len(faces),
        "vertex_count": len(verts),
        "watertight": bool(mesh.is_watertight),
        "bbox_min_mm": [round(float(x), 3) for x in bmin],
        "bbox_max_mm": [round(float(x), 3) for x in bmax],
        "surface_area_mm2": round(float(getattr(mesh, "area", 0.0)), 2),
        "volume_cm3": vol_cm3,
        "frontal_area_m2": frontal_area_m2,
        "degenerate_count": 0,
        "duplicate_count": 0,
        "non_finite_count": non_finite,
    }


def make_step_box_bytes(
    name: str,
    x0: float,
    y0: float,
    z0: float,
    x1: float,
    y1: float,
    z1: float,
) -> bytes:
    """Generate a valid ISO-10303-21 AP214 MANIFOLD_SOLID_BREP STEP box in millimeters (for tests & fixtures)."""
    pts = [
        (x0, y0, z0),
        (x1, y0, z0),
        (x1, y1, z0),
        (x0, y1, z0),
        (x0, y0, z1),
        (x1, y0, z1),
        (x1, y1, z1),
        (x0, y1, z1),
    ]
    edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ]
    faces = [
        ([(0, False), (3, False), (2, False), (1, False)], 0, (0, 0, -1), (1, 0, 0)),
        ([(4, True), (5, True), (6, True), (7, True)], 4, (0, 0, 1), (1, 0, 0)),
        ([(0, True), (9, True), (4, False), (8, False)], 0, (0, -1, 0), (1, 0, 0)),
        ([(2, True), (11, True), (6, False), (10, False)], 2, (0, 1, 0), (-1, 0, 0)),
        ([(3, True), (8, True), (7, False), (11, False)], 3, (-1, 0, 0), (0, -1, 0)),
        ([(1, True), (10, True), (5, False), (9, False)], 1, (1, 0, 0), (0, 1, 0)),
    ]
    lines = [
        "ISO-10303-21;",
        "HEADER;",
        f"FILE_DESCRIPTION(('{name}'),'2;1');",
        f"FILE_NAME('{name}.step','2026-01-01T00:00:00',('talos'),('talos'),'talos','talos','');",
        "FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));",
        "ENDSEC;",
        "DATA;",
        "#1=APPLICATION_CONTEXT('automotive_design');",
        "#2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);",
        "#3=PRODUCT_CONTEXT('',#1,'mechanical');",
        f"#4=PRODUCT('{name}','{name}','',(#3));",
        "#5=PRODUCT_DEFINITION_FORMATION('','',#4);",
        "#6=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');",
        "#7=PRODUCT_DEFINITION('design','',#5,#6);",
        "#8=PRODUCT_DEFINITION_SHAPE('','',#7);",
        "#10=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));",
        "#11=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));",
        "#12=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());",
        "#13=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-05),#10,'distance_accuracy_value','');",
        "#14=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#13))GLOBAL_UNIT_ASSIGNED_CONTEXT((#10,#11,#12))REPRESENTATION_CONTEXT('Context3D','3D Context'));",
    ]
    nid = 100
    v_ids: list[int] = []
    p_ids: list[int] = []
    for x, y, z in pts:
        pid = nid
        nid += 1
        vid = nid
        nid += 1
        lines.append(f"#{pid}=CARTESIAN_POINT('',({x},{y},{z}));")
        lines.append(f"#{vid}=VERTEX_POINT('',#{pid});")
        p_ids.append(pid)
        v_ids.append(vid)
    ec_ids: list[int] = []
    for a, b in edges:
        dx = pts[b][0] - pts[a][0]
        dy = pts[b][1] - pts[a][1]
        dz = pts[b][2] - pts[a][2]
        length = (dx * dx + dy * dy + dz * dz) ** 0.5
        did = nid
        nid += 1
        vec = nid
        nid += 1
        lid = nid
        nid += 1
        ec = nid
        nid += 1
        lines.append(f"#{did}=DIRECTION('',({dx / length},{dy / length},{dz / length}));")
        lines.append(f"#{vec}=VECTOR('',#{did},{length});")
        lines.append(f"#{lid}=LINE('',#{p_ids[a]},#{vec});")
        lines.append(f"#{ec}=EDGE_CURVE('',#{v_ids[a]},#{v_ids[b]},#{lid},.T.);")
        ec_ids.append(ec)
    af_ids: list[int] = []
    for elist, ov, norm, rdir in faces:
        oe_ids: list[int] = []
        for ei, orient in elist:
            oe = nid
            nid += 1
            flag = ".T." if orient else ".F."
            lines.append(f"#{oe}=ORIENTED_EDGE('',*,*,#{ec_ids[ei]},{flag});")
            oe_ids.append(oe)
        el = nid
        nid += 1
        fb = nid
        nid += 1
        dn = nid
        nid += 1
        dr = nid
        nid += 1
        ax = nid
        nid += 1
        pl = nid
        nid += 1
        af = nid
        nid += 1
        oe_list = ",".join(f"#{x}" for x in oe_ids)
        lines.append(f"#{el}=EDGE_LOOP('',({oe_list}));")
        lines.append(f"#{fb}=FACE_OUTER_BOUND('',#{el},.T.);")
        lines.append(f"#{dn}=DIRECTION('',({norm[0]},{norm[1]},{norm[2]}));")
        lines.append(f"#{dr}=DIRECTION('',({rdir[0]},{rdir[1]},{rdir[2]}));")
        lines.append(f"#{ax}=AXIS2_PLACEMENT_3D('',#{p_ids[ov]},#{dn},#{dr});")
        lines.append(f"#{pl}=PLANE('',#{ax});")
        lines.append(f"#{af}=ADVANCED_FACE('',(#{fb}),#{pl},.T.);")
        af_ids.append(af)
    cs = nid
    nid += 1
    msb = nid
    nid += 1
    sr = nid
    nid += 1
    sdr = nid
    nid += 1
    af_list = ",".join(f"#{x}" for x in af_ids)
    lines.append(f"#{cs}=CLOSED_SHELL('',({af_list}));")
    lines.append(f"#{msb}=MANIFOLD_SOLID_BREP('{name}',#{cs});")
    lines.append(f"#{sr}=ADVANCED_BREP_SHAPE_REPRESENTATION('{name}',(#{msb}),#14);")
    lines.append(f"#{sdr}=SHAPE_DEFINITION_REPRESENTATION(#8,#{sr});")
    lines.append("ENDSEC;")
    lines.append("END-ISO-10303-21;")
    return ("\n".join(lines) + "\n").encode("utf-8")
