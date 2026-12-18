# 2D rear-wing section: cold vs mapped-warm restart

`benchmark.py` measures how much a mapped warm start (`mapFields` from the converged baseline) saves over
a cold start (`potentialFoam`) when the flap angle changes by a small amount. It uses a two-dimensional midspan section of the
rear wing CAD. The section comes from `geometry.wings.rear_profile`, the same function that builds the CAD.

## Usage

Run from `research/incremental-cfd/`. `--out` must be new or empty.

```bash
# geometry contract checks + gmsh meshes only (no Docker, a few seconds)
python simulation/benchmark.py --out build/mesh-check --mesh-only

# full benchmark: baseline 0 deg, cold + warm at +0.5 and +2 deg (serial, one core)
python simulation/benchmark.py --out build/section --max-iterations 800
```

This needs `opencfd/openfoam-default:2406` locally (`docker image inspect` must succeed). The script does not pull images.
Useful options: `--deltas 0.5,2`, `--max-iterations 2000`, `--cpuset 2` (pin the container to one core),
`--map-method mapNearest|interpolate|cellPointInterpolate`, `--stage-timeout-min 30`,
`--wall-size-mm 1.5`, `--growth 0.17`. Run `--help` for all options.

Exit status: `0` all runs completed and converged under the rule below; `2` all runs completed but at least one did
not converge, so the comparisons are not valid; `1` a stage failed (geometry, mesh, Docker, OpenFOAM error, timeout).

## What runs

| Step | Where | Notes |
| --- | --- | --- |
| geometry | host | `rear_profile(flap_delta_deg=d)` for 0 and each delta. Checks keys, ≥ 8 finite points, no zero-length edges (duplicate closing point), no self-intersection, no overlap or containment between elements. Records the minimum slot gap; ≤ 12 mm is reported as a problem. |
| gmsh | host | CAD (x, z) mm → OpenFOAM (x, y) m. Rectangular domain from the **baseline** section: 8 chords upstream, 15 downstream, ±8 chords vertically. Splines between sharp corners and LE/TE. Triangles grow linearly from the foils (1.5 mm wall, 0.6 mm at LE/TE, growth 0.17), with a 6 mm band along the wake line. One prism layer, 0.01 m deep. ASCII MSH 2.2. About 22–23k cells per angle on the current geometry. Output is deterministic (same sha256 on repeat). |
| gmshToFoam, checkMesh | Docker | Patch types are written in Python between the two steps: `inlet`, `outlet`, `sides` (slip), `mainplane` and `flap` (wall), `frontAndBack` (empty). The step fails if checkMesh reports any failed check or a cell count different from gmsh. |
| baseline `d0p00` | Docker | `potentialFoam` → `simpleFoam` |
| `cold_<d>` | Docker | `potentialFoam` → `simpleFoam` on the remeshed angle |
| `warm_<d>` | Docker | `mapFields ../baseline_d0p00 -sourceTime latestTime -mapMethod mapNearest` → `simpleFoam`. No potentialFoam. `system/mapFieldsDict` has empty `patchMap` and `cuttingPatches`, so only the internal field is mapped and patch values start from the `0/` conditions. |

Cold and warm runs at the same angle use a byte-identical copy of that angle's polyMesh. The polyMesh sha256 is recorded per
case and checked in each comparison (`same_polyMesh`). Only warm runs require the extra `mapFieldsDict`.

**Physics:** incompressible steady RANS, `simpleFoam` SIMPLEC (`consistent yes`), k-omega SST, U = 45 m/s along +x,
ν = 1.5e-5, 1 % intensity, νt/ν = 10. Wall functions are `nutUSpaldingWallFunction`, `omegaWallFunction` and
`kqRWallFunction`. yPlus is written for checking. Spatial schemes are second order (`linearUpwind` for U and `limitedLinear` for k and omega)
with limited gradients.

**Forces:** `forceCoeffs` objects `coeffs_total`, `coeffs_mainplane` and `coeffs_flap` share a fixed reference taken from
the baseline section: lRef = baseline x-extent, Aref = lRef × depth, CofR = quarter of that extent, magUInf = 45,
liftDir = +y (CAD up) and dragDir = +x. **Negative Cl is downforce.**

## Stopping and convergence (same for every run)

- In solver: `residualControl` 1e-5 on p, U, k and omega (`--stop-residual`), or the `--max-iterations` cap (2000).
- Post hoc, causal: a run counts as converged at the first iteration *n* ≥ 100 where every initial residual
  at *n* is ≤ 1e-4 and, over iterations *n*-99..*n*, max-min of total Cl and of total Cd is ≤ 1e-3 × max(|value at *n*|, 0.01).
  Use `--window`, `--residual-tol` and `--coef-rel-tol` to change it. The rule only uses data up to *n*, so a solver monitor could have stopped
  at *n*.
- The time to converge is the `ExecutionTime` that simpleFoam reports at that iteration. Container start-up is excluded. The comparison
  also adds the wall time of the init step (`potentialFoam` or `mapFields`). Mesh time is listed separately and not counted
  because both workflows remesh.

## Outputs (`--out`)

```
results.json                 summary: status, ok, problems, environment, settings, geometry, meshes, cases, comparisons
histories/<case>.json        per iteration: initial/final residuals, linear iterations, ExecutionTime/ClockTime,
                             and every forceCoeffs column for total, mainplane and flap
meshes/<dXpYY>/              mesh.msh, polyMesh, logs/gmshToFoam.log, logs/checkMesh.log
cases/<case>/                complete OpenFOAM case, logs/{potentialFoam|mapFields,simpleFoam}.log, postProcessing/
preflight/                   container environment check and 3 no-op container timings (start-up overhead)
```

Per case, `results.json` has `stages`, `solver`, `final`, `convergence` and `timing_s`:

- `stages`: each container step's command, full `docker run` argv, log path, rc and wall time.
- `solver`: iterations, `stopped_by`, ExecutionTime and bounding message counts.
- `final`: Cd, Cl and CmPitch for total, mainplane and flap, final residuals and yPlus.
- `convergence`: the converged iteration and its time.
- `timing_s`: setup, init container wall, simpleFoam container wall, and solver time in total and to convergence.

Each entry in `comparisons` gives cold/warm values and ratios for iterations and solver time to converge, init cost, full
wall time as run, and the warm minus cold differences in final and converged coefficients.

The script reports success only if every container step returned rc 0, printed `End` and had no `FOAM FATAL`, the
coefficients are finite and present for the final iteration, and checkMesh passed. Any failure is recorded in
`problems` and in the case's `error`, with the log tail. Cases that depend on it are marked `skipped`.

## Limits

This is a 2D, single-layer section with no endplates, tip vortices or car wake. It approximates the midspan only. There
is one run per configuration, with no repeats. The near-wall cells are triangles with wall functions, so check the yPlus
values reported in `final.yPlus`. The cold/warm ratio applies to this mesh, these controls and this flap step.
