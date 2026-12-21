from __future__ import annotations

import math
import re
from pathlib import Path
from typing import Any

from .openfoam_geometry import (
    MESH_PRESETS,
    _find_safe_location_in_mesh,
    _prepare_surface_stl_meters,
)


def _foam_header(cls: str, obj: str, location: str = "") -> str:
    loc_line = f'    location    "{location}";\n' if location else ""
    return (
        "FoamFile\n"
        "{\n"
        "    version     2.0;\n"
        "    format      ascii;\n"
        f"    class       {cls};\n"
        f"{loc_line}"
        f"    object      {obj};\n"
        "}\n\n"
    )


def generate_openfoam_case(
    stl_path: Path,
    case_dir: Path,
    params: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Generate a complete OpenFOAM v2406 steady-RANS k-omega SST case directory with STL in meters."""
    p = params or {}
    u_inf = float(p.get("freestream_ms", p.get("velocity_ms", 35.0)))
    nu = float(p.get("kinematic_viscosity", 1.5e-5))
    rho = float(p.get("air_density", 1.225))
    end_time = int(p.get("max_iterations", 500))
    turb_intensity = float(p.get("turbulence_intensity", 0.01))
    turb_length_m = float(p.get("turbulence_length_m", 0.05))
    n_procs = max(1, int(p.get("n_procs", 1)))
    stl_units = str(p.get("stl_units", "auto"))

    preset_name = str(p.get("mesh_preset", "standard")).strip().lower()
    if preset_name not in MESH_PRESETS:
        preset_name = "standard"
    preset = MESH_PRESETS[preset_name]

    domain_mode = str(p.get("domain_mode", "full")).strip().lower()
    half_car = domain_mode == "half_car_y0"
    moving_ground = bool(p.get("moving_ground", True))
    add_layers = bool(p.get("add_layers", preset["add_layers"]))
    n_layers = int(p.get("n_layers", preset["n_layers"])) if add_layers else 0
    extra_patches = p.get("patches") if isinstance(p.get("patches"), dict) else {}

    k_inlet = 1.5 * (u_inf * turb_intensity) ** 2
    omega_inlet = math.sqrt(max(k_inlet, 1e-12)) / (0.09**0.25 * max(turb_length_m, 1e-4))

    (case_dir / "0").mkdir(parents=True, exist_ok=True)
    (case_dir / "constant" / "triSurface").mkdir(parents=True, exist_ok=True)
    (case_dir / "system").mkdir(parents=True, exist_ok=True)

    surface_stl = case_dir / "constant" / "triSurface" / "wing.stl"
    bmin, bmax, stl_scale = _prepare_surface_stl_meters(stl_path, surface_stl, stl_units=stl_units)

    extra_geom_blocks: list[str] = []
    extra_ref_blocks: list[str] = []
    extra_u_bc: list[str] = []
    extra_p_bc: list[str] = []
    extra_k_bc: list[str] = []
    extra_omega_bc: list[str] = []
    extra_nut_bc: list[str] = []
    force_patch_names = ["wing"]

    for patch_name, patch_spec in extra_patches.items():
        if not isinstance(patch_spec, dict) or not patch_spec.get("stl_path"):
            continue
        safe_patch = re.sub(r"[^a-zA-Z0-9_]", "_", str(patch_name))
        if not safe_patch or safe_patch == "wing":
            continue
        src_extra = Path(str(patch_spec["stl_path"]))
        if not src_extra.is_file():
            continue
        dst_extra = case_dir / "constant" / "triSurface" / f"{safe_patch}.stl"
        _prepare_surface_stl_meters(src_extra, dst_extra, stl_units=stl_units)
        extra_geom_blocks.append(
            f"    {safe_patch}.stl {{ type triSurfaceMesh; name {safe_patch}; }}"
        )
        sl = preset["surf_level"]
        extra_ref_blocks.append(
            f"        {safe_patch} {{ level ({sl[0]} {sl[1]}); patchInfo {{ type wall; }} }}"
        )
        if patch_spec.get("kind") == "rotating_wheel":
            origin = patch_spec.get("origin_m", [0.0, 0.0, 0.25])
            axis = patch_spec.get("axis", [0.0, 1.0, 0.0])
            omega_w = float(patch_spec.get("omega_rad_s", u_inf / 0.25))
            extra_u_bc.append(
                f"    {safe_patch} {{ type rotatingWallVelocity; "
                f"origin ({origin[0]:.4f} {origin[1]:.4f} {origin[2]:.4f}); "
                f"axis ({axis[0]:.4f} {axis[1]:.4f} {axis[2]:.4f}); omega {omega_w:.4f}; }}"
            )
        else:
            extra_u_bc.append(f"    {safe_patch} {{ type noSlip; }}")
        extra_p_bc.append(f"    {safe_patch} {{ type zeroGradient; }}")
        extra_k_bc.append(f"    {safe_patch} {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}")
        extra_omega_bc.append(
            f"    {safe_patch} {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}"
        )
        extra_nut_bc.append(f"    {safe_patch} {{ type nutkWallFunction; value uniform 0; }}")
        force_patch_names.append(safe_patch)

    chord_m = max(bmax[0] - bmin[0], 0.2)
    span_m = max(bmax[1] - bmin[1], 0.5)
    height_m = max(bmax[2] - bmin[2], 0.1)
    ref_area_m2 = round((0.5 if half_car else 1.0) * chord_m * span_m, 5)
    cx = 0.5 * (bmin[0] + bmax[0])
    cy = 0.5 * (bmin[1] + bmax[1])
    cz = 0.5 * (bmin[2] + bmax[2])

    xmin = bmin[0] - 3.0 * chord_m
    xmax = bmax[0] + 7.0 * chord_m
    ymin = 0.0 if half_car else bmin[1] - 2.0 * span_m
    ymax = max(bmax[1] + 2.0 * span_m, ymin + 1.5 * span_m)
    zmin = min(0.0, bmin[2] - 1.5 * height_m)
    zmax = bmax[2] + 3.5 * max(chord_m, height_m)

    loc_in_mesh = _find_safe_location_in_mesh(bmin, bmax, (xmin, ymin, zmin), (xmax, ymax, zmax))
    ground_u_bc = f"fixedValue; value uniform ({u_inf:.4f} 0 0);" if moving_ground else "noSlip;"
    sym_bc = "    symmetry    { type symmetryPlane; }\n" if half_car else ""

    (case_dir / "0" / "U").write_text(
        _foam_header("volVectorField", "U", "0")
        + f"""dimensions      [0 1 -1 0 0 0 0];
internalField   uniform ({u_inf:.4f} 0 0);
boundaryField
{{
    inlet       {{ type fixedValue; value uniform ({u_inf:.4f} 0 0); }}
    outlet      {{ type zeroGradient; }}
    walls       {{ type slip; }}
    ground      {{ type {ground_u_bc} }}
{sym_bc}    wing        {{ type noSlip; }}
{chr(10).join(extra_u_bc)}
}}
"""
    )
    (case_dir / "0" / "p").write_text(
        _foam_header("volScalarField", "p", "0")
        + f"""dimensions      [0 2 -2 0 0 0 0];
internalField   uniform 0;
boundaryField
{{
    inlet       {{ type zeroGradient; }}
    outlet      {{ type fixedValue; value uniform 0; }}
    walls       {{ type slip; }}
    ground      {{ type zeroGradient; }}
{sym_bc}    wing        {{ type zeroGradient; }}
{chr(10).join(extra_p_bc)}
}}
"""
    )
    (case_dir / "0" / "k").write_text(
        _foam_header("volScalarField", "k", "0")
        + f"""dimensions      [0 2 -2 0 0 0 0];
internalField   uniform {k_inlet:.6e};
boundaryField
{{
    inlet       {{ type fixedValue; value uniform {k_inlet:.6e}; }}
    outlet      {{ type zeroGradient; }}
    walls       {{ type slip; }}
    ground      {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}
{sym_bc}    wing        {{ type kqRWallFunction; value uniform {k_inlet:.6e}; }}
{chr(10).join(extra_k_bc)}
}}
"""
    )
    (case_dir / "0" / "omega").write_text(
        _foam_header("volScalarField", "omega", "0")
        + f"""dimensions      [0 0 -1 0 0 0 0];
internalField   uniform {omega_inlet:.6e};
boundaryField
{{
    inlet       {{ type fixedValue; value uniform {omega_inlet:.6e}; }}
    outlet      {{ type zeroGradient; }}
    walls       {{ type slip; }}
    ground      {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}
{sym_bc}    wing        {{ type omegaWallFunction; value uniform {omega_inlet:.6e}; }}
{chr(10).join(extra_omega_bc)}
}}
"""
    )
    (case_dir / "0" / "nut").write_text(
        _foam_header("volScalarField", "nut", "0")
        + f"""dimensions      [0 2 -1 0 0 0 0];
internalField   uniform 0;
boundaryField
{{
    inlet       {{ type calculated; value uniform 0; }}
    outlet      {{ type calculated; value uniform 0; }}
    walls       {{ type slip; }}
    ground      {{ type nutkWallFunction; value uniform 0; }}
{sym_bc}    wing        {{ type nutkWallFunction; value uniform 0; }}
{chr(10).join(extra_nut_bc)}
}}
"""
    )

    (case_dir / "constant" / "transportProperties").write_text(
        _foam_header("dictionary", "transportProperties", "constant")
        + f"transportModel  Newtonian;\nnu              [0 2 -1 0 0 0 0] {nu:.6e};\n"
    )
    (case_dir / "constant" / "turbulenceProperties").write_text(
        _foam_header("dictionary", "turbulenceProperties", "constant")
        + """simulationType  RAS;
RAS
{
    RASModel        kOmegaSST;
    turbulence      on;
    printCoeffs     on;
}
"""
    )

    bx, by, bz = preset["block_cells"]
    if half_car:
        by = max(8, by // 2)
        boundary_block = """    inlet    { type patch; faces ((0 4 7 3)); }
    outlet   { type patch; faces ((2 6 5 1)); }
    ground   { type wall;  faces ((0 3 2 1)); }
    symmetry { type symmetryPlane; faces ((0 1 5 4)); }
    walls    { type patch; faces ((4 5 6 7) (3 7 6 2)); }"""
    else:
        boundary_block = """    inlet  { type patch; faces ((0 4 7 3)); }
    outlet { type patch; faces ((2 6 5 1)); }
    ground { type wall;  faces ((0 3 2 1)); }
    walls  { type patch; faces ((4 5 6 7) (0 1 5 4) (3 7 6 2)); }"""

    (case_dir / "system" / "blockMeshDict").write_text(
        _foam_header("dictionary", "blockMeshDict", "system")
        + f"""scale   1;
vertices
(
    ({xmin:.4f} {ymin:.4f} {zmin:.4f})
    ({xmax:.4f} {ymin:.4f} {zmin:.4f})
    ({xmax:.4f} {ymax:.4f} {zmin:.4f})
    ({xmin:.4f} {ymax:.4f} {zmin:.4f})
    ({xmin:.4f} {ymin:.4f} {zmax:.4f})
    ({xmax:.4f} {ymin:.4f} {zmax:.4f})
    ({xmax:.4f} {ymax:.4f} {zmax:.4f})
    ({xmin:.4f} {ymax:.4f} {zmax:.4f})
);
blocks
(
    hex (0 1 2 3 4 5 6 7) ({bx} {by} {bz}) simpleGrading (1 1 1)
);
boundary
(
{boundary_block}
);
"""
    )
    (case_dir / "system" / "surfaceFeatureExtractDict").write_text(
        _foam_header("dictionary", "surfaceFeatureExtractDict", "system")
        + """wing.stl
{
    extractionMethod    extractFromSurface;
    includedAngle       150;
    writeObj            no;
}
"""
    )
    sl_min, sl_max = preset["surf_level"]
    feat_lvl = preset["feat_level"]
    wake_lvl = preset["wake_level"]
    max_global = preset["max_global_cells"]
    layers_flag = "true" if (add_layers and n_layers > 0) else "false"

    (case_dir / "system" / "snappyHexMeshDict").write_text(
        _foam_header("dictionary", "snappyHexMeshDict", "system")
        + f"""castellatedMesh true;
snap            true;
addLayers       {layers_flag};

geometry
{{
    wing.stl
    {{
        type triSurfaceMesh;
        name wing;
    }}
{chr(10).join(extra_geom_blocks)}
    wakeBox
    {{
        type searchableBox;
        min ({bmin[0] - 0.3 * chord_m:.4f} {max(ymin, bmin[1] - 0.15 * span_m):.4f} {max(zmin, bmin[2] - 0.4 * chord_m):.4f});
        max ({bmax[0] + 2.5 * chord_m:.4f} {bmax[1] + 0.15 * span_m:.4f} {bmax[2] + 0.8 * chord_m:.4f});
    }}
}};

castellatedMeshControls
{{
    maxLocalCells 500000;
    maxGlobalCells {max_global};
    minRefinementCells 10;
    maxLoadUnbalance 0.10;
    nCellsBetweenLevels 3;
    features ( {{ file "wing.eMesh"; level {feat_lvl}; }} );
    refinementSurfaces
    {{
        wing {{ level ({sl_min} {sl_max}); patchInfo {{ type wall; }} }}
{chr(10).join(extra_ref_blocks)}
    }}
    resolveFeatureAngle 30;
    refinementRegions
    {{
        wakeBox {{ mode inside; levels ((1E15 {wake_lvl})); }}
    }}
    locationInMesh ({loc_in_mesh[0]:.4f} {loc_in_mesh[1]:.4f} {loc_in_mesh[2]:.4f});
    allowFreeStandingZoneFaces true;
}}

snapControls
{{
    nSmoothPatch 3;
    tolerance 2.0;
    nSolveIter 30;
    nRelaxIter 5;
    nFeatureSnapIter 10;
    implicitFeatureSnap false;
    explicitFeatureSnap true;
    multiRegionFeatureSnap false;
}}

addLayersControls
{{
    relativeSizes true;
    layers {{ "wing.*" {{ nSurfaceLayers {max(1, n_layers)}; }} }}
    expansionRatio 1.2;
    finalLayerThickness 0.35;
    minThickness 0.1;
    nGrow 0;
    featureAngle 60;
    nRelaxIter 3;
    nSmoothSurfaceNormals 1;
    nSmoothNormals 3;
    nSmoothThickness 10;
    maxFaceThicknessRatio 0.5;
    maxThicknessToMedialRatio 0.3;
    minMedialAxisAngle 90;
    nBufferCellsNoExtrude 0;
    nLayerIter 30;
}}

meshQualityControls
{{
    maxNonOrtho 65;
    maxBoundarySkewness 20;
    maxInternalSkewness 4;
    maxConcave 80;
    minVol 1e-13;
    minTetQuality 1e-15;
    minArea -1;
    minTwist 0.02;
    minDeterminant 0.001;
    minFaceWeight 0.02;
    minVolRatio 0.01;
    minTriangleTwist -1;
    nSmoothScale 4;
    errorReduction 0.75;
}}
mergeTolerance 1e-6;
"""
    )
    patches_list_str = " ".join(force_patch_names)
    slice_y = 0.05 * (ymax - ymin) if half_car else cy
    wake_x = bmax[0] + 0.5 * chord_m
    write_interval = max(1, min(end_time, max(25, end_time // 2)))
    (case_dir / "system" / "controlDict").write_text(
        _foam_header("dictionary", "controlDict", "system")
        + f"""application     simpleFoam;
startFrom       startTime;
startTime       0;
stopAt          endTime;
endTime         {end_time};
deltaT          1;
writeControl    timeStep;
writeInterval   {write_interval};
purgeWrite      1;
writeFormat     binary;
writePrecision  6;
writeCompression off;
timeFormat      general;
timePrecision   6;
runTimeModifiable true;

functions
{{
    forceCoeffs
    {{
        type            forceCoeffs;
        libs            (forces);
        writeControl    timeStep;
        writeInterval   1;
        patches         ({patches_list_str});
        rho             rhoInf;
        rhoInf          {rho:.4f};
        liftDir         (0 0 1);
        dragDir         (1 0 0);
        CofR            ({cx:.4f} {cy:.4f} {cz:.4f});
        pitchAxis       (0 1 0);
        magUInf         {u_inf:.4f};
        lRef            {chord_m:.4f};
        Aref            {ref_area_m2:.5f};
    }}
    talosSurfaces
    {{
        type            surfaces;
        libs            (sampling);
        writeControl    writeTime;
        surfaceFormat   vtk;
        formatOptions
        {{
            vtk
            {{
                format  ascii;
            }}
        }}
        fields          (p U);
        interpolationScheme cellPoint;
        surfaces
        {{
            wingSurface
            {{
                type        patch;
                patches     ({patches_list_str});
                interpolate true;
                triangulate true;
            }}
            centerlineY0
            {{
                type        cuttingPlane;
                planeType   pointAndNormal;
                pointAndNormalDict
                {{
                    point   ({cx:.4f} {slice_y:.4f} {cz:.4f});
                    normal  (0 1 0);
                }}
                interpolate true;
                triangulate true;
            }}
            wakeX
            {{
                type        cuttingPlane;
                planeType   pointAndNormal;
                pointAndNormalDict
                {{
                    point   ({wake_x:.4f} {slice_y:.4f} {cz:.4f});
                    normal  (1 0 0);
                }}
                interpolate true;
                triangulate true;
            }}
        }}
    }}
}}
"""
    )
    (case_dir / "system" / "fvSchemes").write_text(
        _foam_header("dictionary", "fvSchemes", "system")
        + """ddtSchemes      { default steadyState; }
gradSchemes     { default Gauss linear; grad(U) cellLimited Gauss linear 1; }
divSchemes
{
    default                     none;
    div(phi,U)                  bounded Gauss linearUpwindV grad(U);
    div(phi,k)                  bounded Gauss upwind;
    div(phi,omega)              bounded Gauss upwind;
    div((nuEff*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes { default Gauss linear corrected; }
interpolationSchemes { default linear; }
snGradSchemes    { default corrected; }
wallDist         { method meshWave; }
"""
    )
    (case_dir / "system" / "fvSolution").write_text(
        _foam_header("dictionary", "fvSolution", "system")
        + """solvers
{
    p { solver GAMG; smoother GaussSeidel; tolerance 1e-7; relTol 0.01; }
    Phi { $p; }
    "(U|k|omega)" { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-8; relTol 0.05; }
}
potentialFlow
{
    nNonOrthogonalCorrectors 4;
}
SIMPLE
{
    nNonOrthogonalCorrectors 1;
    consistent yes;
    residualControl
    {
        p       1e-4;
        U       1e-4;
        "(k|omega)" 1e-4;
    }
}
relaxationFactors
{
    fields      { p 0.3; }
    equations   { U 0.7; k 0.7; omega 0.7; }
}
"""
    )
    (case_dir / "system" / "decomposeParDict").write_text(
        _foam_header("dictionary", "decomposeParDict", "system")
        + f"numberOfSubdomains {n_procs};\nmethod scotch;\n"
    )

    return {
        "case_dir": str(case_dir),
        "freestream_ms": u_inf,
        "air_density_kg_m3": rho,
        "stl_scale_to_m": stl_scale,
        "stl_bbox_min_m": [round(v, 5) for v in bmin],
        "stl_bbox_max_m": [round(v, 5) for v in bmax],
        "chord_m": round(chord_m, 4),
        "span_m": round(span_m, 4),
        "ref_area_m2": ref_area_m2,
        "domain_min_m": [round(v, 4) for v in (xmin, ymin, zmin)],
        "domain_max_m": [round(v, 4) for v in (xmax, ymax, zmax)],
        "location_in_mesh_m": [round(v, 4) for v in loc_in_mesh],
        "mesh_preset": preset_name,
        "domain_mode": "half_car_y0" if half_car else "full",
        "moving_ground": moving_ground,
        "add_layers": add_layers and n_layers > 0,
        "n_procs": n_procs,
        "patches": force_patch_names,
        "max_iterations": end_time,
        "turbulence_model": "kOmegaSST",
    }


