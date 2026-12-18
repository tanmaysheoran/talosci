"""Draw a common-plane comparison of two OpenFOAM velocity fields."""

import argparse
from pathlib import Path

import numpy as np
from matplotlib.tri import LinearTriInterpolator, Triangulation
from PIL import Image
from vtkmodules.util.numpy_support import vtk_to_numpy
from vtkmodules.vtkFiltersCore import vtkTriangleFilter
from vtkmodules.vtkIOXML import vtkXMLPolyDataReader


def sample(case):
    slices = (case / "postProcessing/talosSurfaces").glob("*/centerlineY0.vtp")
    reader = vtkXMLPolyDataReader()
    reader.SetFileName(str(max(slices, key=lambda p: float(p.parent.name))))
    triangles = vtkTriangleFilter()
    triangles.SetInputConnection(reader.GetOutputPort())
    triangles.Update()
    data = triangles.GetOutput()
    x, y, z = vtk_to_numpy(data.GetPoints().GetData()).T
    cells = vtk_to_numpy(data.GetPolys().GetConnectivityArray()).reshape(-1, 3)
    # Preserve OpenFOAM's section connectivity so we never interpolate across
    # an airfoil. Both cuts must be at the same spanwise station.
    grid = Triangulation(x, z, cells)
    gx, gz = np.meshgrid(np.linspace(3.55, 4.75, 1200), np.linspace(1.05, 0.45, 600))
    u = vtk_to_numpy(data.GetPointData().GetArray("U"))
    velocity = np.ma.column_stack(
        [LinearTriInterpolator(grid, field)(gx, gz).ravel() for field in u.T]
    )
    valid = ~np.ma.getmaskarray(velocity).any(axis=1)
    if valid.mean() < 0.94:
        raise RuntimeError("Slice misses the fluid domain")
    return velocity.filled(0), valid, y.mean()


def render(directory: Path, out: Path):
    baseline, valid0, y0 = sample(directory / "base")
    edited, valid1, y1 = sample(directory / "cold")
    np.testing.assert_allclose(y0, y1, atol=1e-6)
    print(f"Cut at Y = {y0:.6g} m")
    magnitude = np.linalg.norm(edited - baseline, axis=1)
    # Clip at 5 m/s so the near wake remains legible.
    colors = np.array(
        [[13, 19, 33], [22, 64, 106], [34, 158, 181], [119, 231, 202], [254, 197, 88]]
    )
    rgb = np.column_stack([np.interp(magnitude, [0, 0.25, 1, 2.5, 5], c) for c in colors.T])
    rgb[~(valid0 & valid1)] = [245, 246, 249]
    Image.fromarray(rgb.reshape(600, 1200, 3).astype("uint8")).save(out, lossless=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cases", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    render(args.cases, args.output)
