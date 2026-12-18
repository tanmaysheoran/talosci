"""Run a three-dimensional warm-start pilot on the two CAD lifting elements."""

import argparse
import hashlib
import json
import re
import shutil
from pathlib import Path
from time import perf_counter

import cadquery as cq
import numpy as np
from geometry import wings
from talos_ci.workers.aero_openfoam import (
    DEFAULT_DOCKER_IMAGE,
    generate_openfoam_case,
    parse_checkmesh_output,
    parse_force_coeffs,
    parse_simplefoam_residuals,
)
from talos_ci.workers.docker_runner import run_container


def surface(out, angle):
    elements = wings.rear_elements(angle)
    # Temporary mesher input, never the source of the next CAD revision.
    if (
        not cq.Compound.makeCompound(elements)
        .scale(0.001)
        .exportStl(str(out), tolerance=0.00008, angularTolerance=0.1, relative=False)
    ):
        raise ValueError("Could not triangulate the rear wing")


def run(case: Path, stage: str, command: str):
    start = perf_counter()
    with (case / f"log.{stage}").open("w") as log:
        output = run_container(
            case_dir=case.parent,
            command=f"cd {case.name} && {command}",
            image=DEFAULT_DOCKER_IMAGE,
            step=stage,
            cpus=1,
            memory_gb=3,
            on_log_line=lambda line: print(line, file=log),
        )
    return output, round(perf_counter() - start, 3)


def mesh(case: Path, template: Path, angle: float):
    from vtkmodules.vtkFiltersCore import vtkPolyDataConnectivityFilter
    from vtkmodules.vtkIOXML import vtkXMLPolyDataReader

    shutil.copytree(template, case)
    if angle:
        surface(case / "constant/triSurface/wing.stl", angle)
    log, seconds = run(
        case, "mesh", "blockMesh && surfaceFeatureExtract && snappyHexMesh -overwrite && checkMesh"
    )
    metrics = parse_checkmesh_output(log)
    if metrics.quality_violations() or not metrics.cells:
        raise ValueError(f"{case.name}: {metrics.to_dict()}")
    # checkMesh verifies the fluid mesh, not that the slot stayed open.
    _, check_s = run(
        case,
        "connectivity",
        "foamToVTK -time 0 -no-internal -no-fields -patches '(wing)' -name inspect",
    )
    data = vtkXMLPolyDataReader()
    data.SetFileName(str(next((case / "inspect").rglob("wing.vtp"))))
    regions = vtkPolyDataConnectivityFilter()
    regions.SetInputConnection(data.GetOutputPort())
    regions.SetExtractionModeToAllRegions()
    regions.Update()
    count = regions.GetNumberOfExtractedRegions()
    if count != 2:
        raise ValueError(f"{case}: expected separate mainplane and flap; got {count} regions")
    return {**metrics.to_dict(), "wing_regions": count, "mesh_s": seconds, "check_s": check_s}


def solve(case: Path, warm=False):
    mapping = 0
    if warm:
        # The wing moved, so leave target patches and uncovered cells initialized
        # to the new case's boundary conditions and map only the volume solution.
        (case / "system/mapFieldsDict").write_text(
            "FoamFile { version 2.0; format ascii; class dictionary; object mapFieldsDict; }\n"
            "patchMap ();\ncuttingPatches ();\n"
        )
        _, mapping = run(case, "map", "mapFields ../base -sourceTime latestTime")
        for field in ["U", "p", "k", "omega"]:
            if b"nonuniform" not in (case / "0" / field).read_bytes():
                raise ValueError(f"{field} was not mapped")

    log, seconds = run(case, "solve", "simpleFoam")
    history = parse_simplefoam_residuals(log)
    forces = parse_force_coeffs(case / "postProcessing/forceCoeffs/0/coefficient.dat")
    digest = hashlib.sha256()
    for item in ("points", "faces", "owner", "neighbour", "boundary"):
        digest.update((case / "constant/polyMesh" / item).read_bytes())
    return {
        "mesh_sha256": digest.hexdigest(),
        "map_s": mapping,
        "solve_s": seconds,
        "solver_cpu_s": float(re.findall(r"ExecutionTime = ([\d.]+) s", log)[-1]),
        "last": history[-1],
        **forces,
        "converged": "SIMPLE solution converged" in log and forces["forces_converged"],
    }


def fields(case: Path):
    """Cell values in OpenFOAM label order, without interpolation to vertices."""
    run(case, "vtk", "foamToVTK -latestTime -fields '(p U)' -no-boundary -no-point-data")
    from vtkmodules.util.numpy_support import vtk_to_numpy
    from vtkmodules.vtkFiltersVerdict import vtkCellSizeFilter
    from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader

    reader = vtkXMLUnstructuredGridReader()
    reader.SetFileName(str(next((case / "VTK").rglob("*.vtu"))))
    sizes = vtkCellSizeFilter()
    sizes.SetInputConnection(reader.GetOutputPort())
    sizes.Update()
    data = sizes.GetOutput().GetCellData()
    return tuple(vtk_to_numpy(data.GetArray(k)).copy() for k in ("U", "p", "Volume"))


def field_errors(cold, warm):
    u0, p0, vol = fields(cold)
    u1, p1, vol1 = fields(warm)
    if not np.array_equal(vol, vol1) or vol.sum() <= 0:
        raise ValueError("Cell volumes must agree on the target mesh")
    # Kinematic pressure, rho cancels in Cp. Report a local maximum too;
    # a large uniform far field dilutes the volume-averaged difference.
    du = np.linalg.norm(u0 - u1, axis=1) / 45.0
    dcp = np.abs(p0 - p1) / (0.5 * 45.0**2)
    return {
        name: {"rms": float(np.sqrt(np.average(v**2, weights=vol))), "max": float(v.max())}
        for name, v in (("delta_U_over_Uinf", du), ("delta_Cp", dcp))
    }


def experiment(out: Path, delta: float):
    out.mkdir(parents=True, exist_ok=False)
    template = out / "template"
    surface(out / "base.stl", 0.0)
    # Generate once from the baseline. In particular Aref, lRef, wake box,
    # reference point, far field and background grid must not follow the flap.
    meta = generate_openfoam_case(
        out / "base.stl",
        template,
        {
            "stl_units": "m",
            "mesh_preset": "standard",
            "domain_mode": "half_car_y0",
            "freestream_ms": 45,
            "add_layers": False,
            "max_iterations": 600,
        },
    )
    # The generic preset permits boundary skewness up to 20, while the Talos
    # post-mesh gate requires < 4 on *all* faces. Enforce that during snapping.
    snappy = template / "system/snappyHexMeshDict"
    settings = snappy.read_text().replace("maxBoundarySkewness 20;", "maxBoundarySkewness 3.9;")
    # Spanwise box around the slot for all three flap settings. A cell in
    # the initial mesh is comparable to the entire gap at surface level 3.
    settings = settings.replace(
        "    wakeBox\n",
        """    slot
    {
        type searchableBox;
        min (4.060 0 0.680);
        max (4.130 0.540 0.750);
    }
    wakeBox
""",
    ).replace(
        "        wakeBox {",
        """        slot { mode inside; levels ((1E15 5)); }
        wakeBox {""",
    )
    snappy.write_text(settings)
    result = {
        "image": DEFAULT_DOCKER_IMAGE,
        "delta_deg": delta,
        "reference_area_m2": meta["ref_area_m2"],
        "reference_chord_m": meta["chord_m"],
    }
    base, cold, warm = (out / name for name in ("base", "cold", "warm"))
    base_mesh = mesh(base, template, 0)
    target_mesh = mesh(cold, template, delta)
    shutil.copytree(cold, warm)
    for case, stats in ((base, base_mesh), (cold, target_mesh), (warm, target_mesh)):
        result[case.name] = {**stats, **solve(case, warm=case == warm)}
        print(case.name, result[case.name], flush=True)
        (out / "finite-span.json").write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    if result["cold"]["mesh_sha256"] != result["warm"]["mesh_sha256"]:
        raise ValueError("Target mesh changed between runs")
    result["field_errors"] = field_errors(cold, warm)
    (out / "finite-span.json").write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="New directory for cases and logs")
    parser.add_argument("--delta", type=float, default=2.0, help="Rear flap increment in degrees")
    args = parser.parse_args()
    experiment(args.out, args.delta)
