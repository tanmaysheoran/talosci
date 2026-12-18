"""Build the W12-inspired research assembly, its constituent STEP files and WebGL model."""

import argparse
import json
import re
from pathlib import Path

import cadquery as cq
import numpy as np
import trimesh
from geometry import body, running_gear, wings
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from trimesh.visual import TextureVisuals
from trimesh.visual.material import PBRMaterial

# sRGB, metalness, roughness. STEP uses sRGB and glTF expects linear RGB.
FINISHES = {
    "black": ("14181c", 0.32, 0.29),
    "graphite": ("30373e", 0.65, 0.28),
    "carbon": ("22282d", 0.21, 0.44),
    "rubber": ("262628", 0.00, 0.80),
    "teal": ("00dfc7", 0.28, 0.28),
    "silver": ("c6cdd3", 0.74, 0.31),
    "red": ("df252c", 0.08, 0.40),
    "glass": ("36586a", 0.72, 0.12),
    "white": ("f5f5f5", 0.12, 0.38),
    "gold": ("d79b42", 0.72, 0.28),
}


def assemble(flap_delta_deg: float):
    parts = body.build() + wings.build(flap_delta_deg) + running_gear.build()
    seen = set()
    for name, group, finish, shape in parts:
        if name in seen or not re.fullmatch(r"[a-z][a-z0-9_]*", name):
            raise ValueError(f"Invalid or duplicate part name: {name!r}")
        seen.add(name)
        if finish not in FINISHES or not group:
            raise ValueError(f"Unknown finish or missing group for {name}")
        if not shape.isValid() or not shape.Solids() or shape.Volume() <= 0:
            raise ValueError(f"Invalid or empty CAD part: {name}")
    return parts


def tessellate(shape, finish):
    # Use absolute deflection in mm so that small rim details and large body
    # panels share a chord error budget. Preserve separate normals at CAD edges.
    BRepMesh_IncrementalMesh(shape.wrapped, 0.35, False, 0.18, True)
    points, triangles = shape.tessellate(0.35, 0.18)
    color, metallic, roughness = FINISHES[finish]
    material = PBRMaterial(
        name=finish,
        baseColorFactor=[*bytes.fromhex(color), 255],
        metallicFactor=metallic,
        roughnessFactor=roughness,
    )
    # Rotate each part to glTF's Y-up convention. Trimesh may omit the scene
    # root, so an axis transform on the first exported node is not sufficient.
    return trimesh.Trimesh(
        vertices=np.array([(p.x, p.z, -p.y) for p in points]) / 1000,
        faces=triangles,
        visual=TextureVisuals(material=material),
        process=False,
    )


def finish_gltf(tree):
    for material in tree["materials"]:
        pbr = material["pbrMetallicRoughness"]
        rgb = np.array(pbr["baseColorFactor"][:3])
        linear = np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)
        pbr["baseColorFactor"] = [*linear.tolist(), 1.0]


def export(out: Path, flap_delta_deg: float, individual: bool):
    parts = assemble(flap_delta_deg)
    out.mkdir(parents=True, exist_ok=True)
    scene = trimesh.Scene(base_frame="vehicle")
    components = {}
    manifest = []
    for name, group, finish, shape in parts:
        if group not in components:
            components[group] = cq.Assembly(name=group + "_assembly")
        color = cq.Color("#" + FINISHES[finish][0])
        components[group].add(shape, name=name, color=color)
        if individual:
            dest = out / "parts" / group
            dest.mkdir(parents=True, exist_ok=True)
            shape.exportStep(str(dest / f"{name}.step"))
        mesh = tessellate(shape, finish)
        if not len(mesh.faces) or not np.isfinite(mesh.vertices).all():
            raise ValueError(f"Bad tessellation: {name}")
        scene.add_geometry(mesh, geom_name=name, node_name=name)
        manifest.append({"name": name, "group": group, "material": finish})

    glb = trimesh.exchange.gltf.export_glb(
        scene, include_normals=True, tree_postprocessor=finish_gltf
    )
    (out / "w12.glb").write_bytes(glb)
    (out / "parts.json").write_text(json.dumps(manifest, indent=2) + "\n")
    vehicle = cq.Assembly(name="Talos W12 study")
    for assembly in components.values():
        vehicle.add(assembly)
    vehicle.export(str(out / "w12.step"))
    print(f"{len(parts)} parts in {len(components)} groups, {scene.triangles.shape[0]:,} triangles")
    print(f"CAD extents (m): {scene.extents.round(4)}, rear flap delta: {flap_delta_deg:+g}°")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("build/w12"))
    parser.add_argument("--flap-delta-deg", type=float, default=0.0)
    parser.add_argument("--individual", action="store_true", help="Also export one STEP per part")
    args = parser.parse_args()
    export(args.out, args.flap_delta_deg, args.individual)
