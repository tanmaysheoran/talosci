"""Round-trip the published assembly and check that the simulated sections match CAD."""

import argparse
import json
from pathlib import Path

import cadquery as cq
import numpy as np
import trimesh
from geometry import body, running_gear
from geometry.wings import rear_profile, rear_wing
from OCP.BRepGProp import BRepGProp
from OCP.GProp import GProp_GProps
from scipy.optimize import linear_sum_assignment
from scipy.spatial.distance import cdist
from vehicle import assemble, tessellate


def volume(solid):
    # Split the integration at spline knots. Fixed-order quadrature can give
    # different answers for the same thin, highly cambered foil after rotation.
    props = GProp_GProps()
    error = BRepGProp.VolumePropertiesGK_s(solid.wrapped, props, 1e-6, True, True)
    if error < 0 or props.Mass() <= 0:
        raise ValueError("Expected a closed positive solid")
    return props.Mass()


def check_interfaces(parts):
    """Catch misplaced mounts even when each separate solid is valid."""
    # The attachment points are allowed to overlap the body, but must not
    # project into the flow below the floor or the diffuser ceiling.
    underside = [(body.DIFF_X0, 0), (body.DIFF_X1, 0), *reversed(body.diffuser_underside())]
    channel = body._prism_xz(underside, -body.DIFF_HALF_W, body.DIFF_HALF_W)
    feet = parts["halo_hoop"].intersect(parts["monocoque"]).Solids()
    for side, suffix, sign in (("right", "r", 1), ("left", "l", -1)):
        assert any(s.Center().y * sign > 0 for s in feet), f"Detached {side} halo foot"
        for axle, mounts in running_gear.AXLES:
            for x, y, z in (
                *mounts.lower_inboard,
                *mounts.upper_inboard,
                mounts.rod_in,
                mounts.steer_in,
            ):
                parent = "gearbox" if axle.name == "rear" else ("nose" if x < 0 else "monocoque")
                assert parts[parent].isInside((x, sign * y, z)), (
                    f"Pickup outside {parent}: {(x, y, z)}"
                )
        front = parts[f"fw_pylon_{suffix}"]
        rear = parts[f"rear_pylon_{suffix}"]
        assert front.distance(parts["nose"]) < 1e-5, f"Detached {side} front pylon"
        assert rear.distance(parts["gearbox"]) < 1e-5, f"Detached {side} rear pylon"
        assert rear.distance(parts["exhaust"]) > 0, f"{side} pylon intersects exhaust"
        pod = parts[f"sidepod_{side}"]
        assert pod.BoundingBox().zmin >= body.FLOOR_Z0, f"{side} sidepod below floor"
        assert not pod.intersect(channel).Solids(), f"{side} sidepod inside diffuser"
        for name in (f"rear_pylon_{suffix}", f"rear_{side}_lower_wishbone", f"rear_{side}_pullrod"):
            assert parts[name].distance(parts["diffuser"]) > 0, f"{name} intersects diffuser"


def verify(directory: Path):
    assembly = assemble(0.0)
    check_interfaces({name: shape for name, _, _, shape in assembly})
    expected = {name for name, *_ in assembly}
    manifest = json.loads((directory / "parts.json").read_text())
    assert manifest == [
        {"name": name, "group": group, "material": material}
        for name, group, material, _ in assembly
    ]
    scene = trimesh.load_scene(directory / "w12.glb")
    assert set(scene.graph.nodes_geometry) == expected
    shapes = [shape for *_, shape in assembly]
    solids = sum(len(shape.Solids()) for shape in shapes)
    restored = cq.importers.importStep(str(directory / "w12.step")).solids().vals()
    assert len(restored) == solids, f"STEP: got {len(restored)} of {solids} solids"
    assert all(s.isValid() for s in restored), "Invalid STEP solid"

    def bounds_mm(shape):
        b = shape.BoundingBox()
        return [b.xmin, b.ymin, b.zmin, b.xmax, b.ymax, b.zmax]

    # Import order is arbitrary. Match the solids by their six extrema rather
    # than sorting by volume (e.g. mirrored upright pairs can switch order).
    originals = [s for shape in shapes for s in shape.Solids()]
    distances = cdist(
        [bounds_mm(s) for s in originals], [bounds_mm(s) for s in restored], "chebyshev"
    )
    i, j = linear_sum_assignment(distances)
    assert distances[i, j].max() < 0.1, "STEP bounds differ by >= 0.1 mm"
    source = np.array([volume(s) for s in originals])[i]
    target = np.array([volume(s) for s in restored])[j]
    print(
        f"STEP: max bounds error {distances[i, j].max():.5f} mm, "
        f"max relative volume difference {np.max(np.abs(target / source - 1)):.3%}"
    )
    np.testing.assert_allclose(target, source, rtol=1e-4, atol=0.1)
    for name, _, material, shape in assembly:
        matrix, geom = scene.graph[name]
        mesh = scene.geometry[geom].copy().apply_transform(matrix)
        x0, y0, z0, x1, y1, z1 = bounds_mm(shape)
        expected_bounds = np.array([[x0, z0, -y1], [x1, z1, -y0]])
        # OCC can include trimmed-away pieces of a spline in its conservative
        # box (e.g. the sidepod shoulder). Compare to the actual face mesh then.
        if np.max(np.abs(mesh.bounds * 1000 - expected_bounds)) > 1:
            expected_bounds = tessellate(shape, material).bounds * 1000
        np.testing.assert_allclose(mesh.bounds * 1000, expected_bounds, atol=1, err_msg=name)
    # STEP is millimetres, Z-up; the public GLB is metres, Y-up.
    box = cq.Compound.makeCompound(shapes).BoundingBox()
    bounds = [[box.xmin, box.zmin, -box.ymax], [box.xmax, box.zmax, -box.ymin]]
    np.testing.assert_allclose(scene.bounds * 1000, bounds, atol=1)
    print(f"Round trip: {len(expected)} GLB nodes, {solids} STEP solids, bounds {scene.bounds} m")

    for angle in (0.0, 0.5, 2.0):
        parts = {name: shape for name, _, _, shape in rear_wing(angle)}
        gap = parts["rear_mainplane"].distance(parts["rear_flap"])
        assert gap > 0, f"Closed slot at +{angle} degrees"
        for element, points in rear_profile(angle).items():
            shell = parts["rear_" + element].Shells()[0]
            error = max(shell.distance(cq.Vertex.makeVertex(x, 0, z)) for x, z in points)
            print(f"+{angle}° {element}: slot {gap:.3f} mm, max section offset {error:.4f} mm")
            assert error < 0.1, "Section and finite wing differ by >= 0.1 mm"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    verify(parser.parse_args().directory)
