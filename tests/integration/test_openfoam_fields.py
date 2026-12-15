"""Tests for P1: OpenFOAM case hardening, live telemetry parsing, VTK surface Cp & slice extraction."""

from __future__ import annotations

import json
import os
from pathlib import Path

import numpy as np
import pytest
from talos_ci import TalosRepository
from talos_ci.stl_tools import write_binary_stl
from talos_ci.workers import WorkerContext, WorkerRuntime
from talos_ci.workers.aero_openfoam import (
    _build_solve_command,
    _find_safe_location_in_mesh,
    generate_openfoam_case,
    run_openfoam_worker,
)
from talos_ci.workers.geometry import generate_multi_element_wing_stl
from talos_ci.workers.openfoam_common import (
    IncrementalResidualParser,
    extract_surface_field_bundle,
    parse_force_coeffs_history,
    parse_latest_force_coeff_row,
    parse_legacy_vtk_polydata,
)


def _cube_triangles(scale: float = 100.0):
    v = [
        np.array([0, 0, 0], dtype=np.float32) * scale,
        np.array([1, 0, 0], dtype=np.float32) * scale,
        np.array([1, 1, 0], dtype=np.float32) * scale,
        np.array([0, 1, 0], dtype=np.float32) * scale,
        np.array([0, 0, 1], dtype=np.float32) * scale,
        np.array([1, 0, 1], dtype=np.float32) * scale,
        np.array([1, 1, 1], dtype=np.float32) * scale,
        np.array([0, 1, 1], dtype=np.float32) * scale,
    ]
    faces = [
        (0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7),
        (0, 1, 5), (0, 5, 4), (2, 3, 7), (2, 7, 6),
        (0, 4, 7), (0, 7, 3), (1, 2, 6), (1, 6, 5),
    ]
    return [(v[a], v[b], v[c]) for a, b, c in faces]


def test_incremental_residual_parser_and_force_history(tmp_path: Path) -> None:
    parser = IncrementalResidualParser()
    lines = [
        "Time = 1",
        "smoothSolver:  Solving for Ux, Initial residual = 0.25, Final residual = 0.01, No Iterations 3",
        "GAMG:  Solving for p, Initial residual = 0.55, Final residual = 0.02, No Iterations 6",
        "Time = 2",
        "smoothSolver:  Solving for Ux, Initial residual = 0.04, Final residual = 0.002, No Iterations 2",
        "GAMG:  Solving for p, Initial residual = 0.09, Final residual = 0.003, No Iterations 4",
    ]
    emitted = [r for ln in lines if (r := parser.feed(ln)) is not None]
    tail = parser.flush()
    if tail:
        emitted.append(tail)
    assert len(emitted) == 2
    assert emitted[0] == {"iteration": 1.0, "Ux": 0.25, "p": 0.55}
    assert emitted[1] == {"iteration": 2.0, "Ux": 0.04, "p": 0.09}

    coeff_dir = tmp_path / "postProcessing" / "forceCoeffs" / "0"
    coeff_dir.mkdir(parents=True)
    coeff_file = coeff_dir / "coefficient.dat"
    coeff_file.write_text(
        "# Time Cd Cs Cl CmRoll CmPitch\n"
        "1 0.45 0.0 -1.20 0.0 -0.10\n"
        "2 0.40 0.0 -1.40 0.0 -0.12\n",
        encoding="utf-8",
    )
    hist = parse_force_coeffs_history(coeff_file)
    assert len(hist) == 2
    assert hist[-1]["cl"] == -1.4
    assert hist[-1]["cd"] == 0.4
    assert hist[-1]["l_over_d"] == 3.5

    latest = parse_latest_force_coeff_row(tmp_path)
    assert latest is not None
    assert latest["iteration"] == 2.0
    assert latest["cl"] == -1.4


def test_vtk_surface_and_slice_field_extraction(tmp_path: Path) -> None:
    surf_dir = tmp_path / "postProcessing" / "surfaces" / "100"
    surf_dir.mkdir(parents=True)

    # Surface VTK with CELL_DATA pressure (OpenFOAM default when interpolate=false)
    wing_vtk = surf_dir / "wingSurface.vtk"
    wing_vtk.write_text(
        "# vtk DataFile Version 2.0\n"
        "wingSurface\n"
        "ASCII\n"
        "DATASET POLYDATA\n"
        "POINTS 4 float\n"
        "0.0 0.0 0.5\n"
        "0.3 0.0 0.5\n"
        "0.3 0.5 0.5\n"
        "0.0 0.5 0.5\n"
        "POLYGONS 1 5\n"
        "4 0 1 2 3\n"
        "CELL_DATA 1\n"
        "FIELD FieldData 1\n"
        "p 1 1 float\n"
        "-312.5\n",
        encoding="utf-8",
    )

    # Cutting plane slice VTK with POINT_DATA p and U vectors
    slice_vtk = surf_dir / "centerlineY0.vtk"
    slice_vtk.write_text(
        "# vtk DataFile Version 2.0\n"
        "centerlineY0\n"
        "ASCII\n"
        "DATASET POLYDATA\n"
        "POINTS 3 float\n"
        "0.0 0.0 0.0\n"
        "1.0 0.0 0.0\n"
        "0.5 0.0 1.0\n"
        "POLYGONS 1 4\n"
        "3 0 1 2\n"
        "POINT_DATA 3\n"
        "FIELD FieldData 2\n"
        "p 1 3 float\n"
        "0.0 -156.25 312.5\n"
        "U 3 3 float\n"
        "25 0 0\n"
        "30 4 0\n"
        "20 0 0\n",
        encoding="utf-8",
    )

    parsed = parse_legacy_vtk_polydata(wing_vtk)
    assert parsed["n_points"] == 4
    assert len(parsed["indices"]) == 6  # quad fan-triangulated into 2 triangles

    bundle = extract_surface_field_bundle(tmp_path, u_inf=25.0, rho=1.225)
    assert bundle is not None
    assert bundle["format"] == "talos.surface_field.v1"
    assert bundle["surface"] is not None
    assert bundle["surface"]["name"] == "wingSurface"
    # q_dyn = 0.5 * 25^2 = 312.5 -> Cp = -312.5 / 312.5 = -1.0
    assert bundle["surface"]["fields"]["cp"]["values"][0] == pytest.approx(-1.0, abs=1e-3)
    assert bundle["surface"]["bbox_max"][0] == pytest.approx(300.0, abs=1e-2)  # meters -> mm
    assert len(bundle["slices"]) == 1
    assert bundle["slices"][0]["name"] == "centerlineY0"
    assert "u_mag_ms" in bundle["slices"][0]["fields"]
    assert bundle["slices"][0]["fields"]["u_mag_ms"]["max"] == pytest.approx(30.265, abs=1e-2)


def test_openfoam_case_presets_half_car_multipatch_and_mpi_command(tmp_path: Path) -> None:
    wing = tmp_path / "wing.stl"
    wheel = tmp_path / "wheel.stl"
    write_binary_stl(wing, _cube_triangles(200.0))
    write_binary_stl(wheel, _cube_triangles(150.0))

    case_dir = tmp_path / "half_car_case"
    meta = generate_openfoam_case(
        wing,
        case_dir,
        {
            "freestream_ms": 30.0,
            "mesh_preset": "coarse",
            "domain_mode": "half_car_y0",
            "moving_ground": True,
            "n_procs": 4,
            "patches": {
                "front_wheel": {
                    "stl_path": str(wheel),
                    "kind": "rotating_wheel",
                    "origin_m": [0.1, 0.4, 0.25],
                    "axis": [0.0, 1.0, 0.0],
                    "omega_rad_s": 120.0,
                }
            },
        },
    )
    assert meta["domain_mode"] == "half_car_y0"
    assert meta["mesh_preset"] == "coarse"
    assert meta["add_layers"] is False
    assert "front_wheel" in meta["patches"]
    assert (case_dir / "constant" / "triSurface" / "front_wheel.stl").is_file()
    assert "symmetryPlane" in (case_dir / "system" / "blockMeshDict").read_text()
    assert "rotatingWallVelocity" in (case_dir / "0" / "U").read_text()
    assert "wingSurface" in (case_dir / "system" / "controlDict").read_text()
    assert "centerlineY0" in (case_dir / "system" / "controlDict").read_text()

    loc = _find_safe_location_in_mesh([0, 0, 0.2], [0.4, 0.5, 0.5], (-1.2, 0.0, 0.0), (3.2, 1.5, 1.8))
    assert -1.2 < loc[0] < 3.2 and 0.0 < loc[1] < 1.5 and 0.0 < loc[2] < 1.8

    assert "mpirun -np 4 simpleFoam -parallel" in _build_solve_command(n_procs=4, init_potential=True)
    assert "potentialFoam" in _build_solve_command(n_procs=1, init_potential=True)
    assert "simpleFoam -postProcess -func talosSurfaces" in _build_solve_command(n_procs=1, init_potential=False)


def test_dry_run_emits_telemetry_and_surface_field_output(tmp_path: Path) -> None:
    repo = TalosRepository.init(tmp_path / "repo")
    stl = repo.root / "wing.stl"
    write_binary_stl(stl, _cube_triangles(150.0))

    telemetry_events: list[dict] = []
    runtime = WorkerRuntime(run_id="r1", emit_telemetry=telemetry_events.append)
    out_polar = repo.root / "out" / "polar.json"
    out_res = repo.root / "out" / "residuals.json"
    out_sf = repo.root / "out" / "surface_field.json"
    ctx = WorkerContext(
        repo=repo,
        repo_root=repo.root,
        stage_name="aero",
        profile="cfd",
        regulation_profile="fsae-2026",
        inputs={"mesh": stl},
        input_artifact_ids={},
        outputs={"polar": out_polar, "residuals": out_res, "surface_field": out_sf},
        params={"dry_run": True, "mesh_preset": "coarse"},
        runtime=runtime,
    )
    run_openfoam_worker(ctx)
    assert len(telemetry_events) >= 2
    assert "residuals" in telemetry_events[0]
    assert "forces" in telemetry_events[0]
    res_data = json.loads(out_res.read_text())
    assert len(res_data["forces_history"]) >= 2
    sf_data = json.loads(out_sf.read_text())
    assert sf_data["format"] == "talos.surface_field.v1"


@pytest.mark.skipif(
    os.environ.get("TALOS_DOCKER_TESTS") != "1",
    reason="Set TALOS_DOCKER_TESTS=1 to run live OpenFOAM v2406 meshing+solve+Cp verification.",
)
def test_real_docker_openfoam_end_to_end_mesh_solve_and_cp(tmp_path: Path) -> None:
    """Live end-to-end OpenFOAM v2406 test: parametric wing STL -> snappyHexMesh -> simpleFoam -> Cp & slices."""
    repo = TalosRepository.init(tmp_path / "repo")
    wing_stl = repo.root / "wing.stl"
    generate_multi_element_wing_stl(
        {
            "span_mm": 800.0,
            "mainplane": {"airfoil": "4415", "chord_mm": 260.0, "aoa_deg": 8.0, "z_offset_mm": 400.0},
            "flap": {"enabled": False},
            "endplates": {"enabled": False},
            "mesh": {"span_segs": 16, "chord_segs": 16},
        },
        wing_stl,
    )

    telemetry_events: list[dict] = []
    logs: list[str] = []
    runtime = WorkerRuntime(
        run_id="liveof01",
        log=logs.append,
        emit_telemetry=telemetry_events.append,
        work_dir=tmp_path / "work",
    )
    polar_out = repo.root / "out" / "polar.json"
    res_out = repo.root / "out" / "residuals.json"
    sf_out = repo.root / "out" / "surface_field.json"
    ctx = WorkerContext(
        repo=repo,
        repo_root=repo.root,
        stage_name="aero",
        profile="cfd",
        regulation_profile="fsae-2026",
        inputs={"mesh": wing_stl},
        input_artifact_ids={},
        outputs={"polar": polar_out, "residuals": res_out, "surface_field": sf_out},
        params={
            "freestream_ms": 25.0,
            "max_iterations": 25,
            "cpus": 2,
            "n_procs": 2,
            "memory_gb": 4,
            "mesh_preset": "coarse",
            "init_potential": True,
            "dry_run": False,
        },
        runtime=runtime,
    )
    res = run_openfoam_worker(ctx)
    assert res.mesh_cells > 1000
    assert res.metrics["cd"] > 0.0
    assert res.metrics["cl"] < 0.0  # Inverted motorsport wing must produce negative Cl (downforce)!
    assert len(telemetry_events) >= 3

    sf = json.loads(sf_out.read_text())
    assert sf["surface"] is not None
    assert sf["surface"]["triangle_count"] > 100
    assert "cp" in sf["surface"]["fields"]
    assert len(sf["slices"]) >= 1
    assert "u_mag_ms" in sf["slices"][0]["fields"]
