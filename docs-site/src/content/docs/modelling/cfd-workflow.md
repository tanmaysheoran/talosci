---
title: CFD workflow
description: Run OpenFOAM 2406 snappyHexMesh and simpleFoam from a versioned talos.yaml pipeline, tune meshing and MPI, read residuals and fields, and use gates, caching and compute budgets.
sidebar:
  order: 4
---

A Talos pipeline turns versioned geometry into an OpenFOAM case, meshes and solves it, and records the result against the exact geometry and parameters. This guide uses the Formula Student rear-wing example, but the OpenFOAM stage accepts any STL or STEP surface.

## Prerequisites

- **Components:** the OpenFOAM workers and CFD studies are in the `openfoam` extra. The rear-wing example also uses the geometry, aero-map and lap-time stages, so install `motorsport`. Both are plugins that you [build once](/start/installation/#simulation-plugins).
- **OpenFOAM 2406:** `talos run` on a workstation executes every OpenFOAM step in Docker using `opencfd/openfoam-default:2406`. Docker must be on your `PATH`. A Slurm worker can instead use Apptainer, Singularity, Docker or a native OpenFOAM installation; see [Distributed compute](/modelling/distributed-compute/).

```bash
uv sync --locked --no-dev --extra motorsport
docker pull opencfd/openfoam-default:2406
talos init ./my-wing --example fsae-rear-wing
```

:::note
`talos run --profile fast` needs neither OpenFOAM nor Docker. It uses the NeuralFoil worker. Use it to check the pipeline before spending CFD time.
:::

## How a profile selects the solver

In `talos.yaml`, the aero stage names its worker through the active profile:

```yaml
profiles:
  fast:
    aero_worker: neuralfoil_vlm
  cfd:
    aero_worker: openfoam_simplefoam

stages:
  aero:
    worker: "@profile.aero_worker"
    depends_on: [geometry]
    inputs:
      mesh: geometry.mesh        # STL written by the geometry stage
      spec: params/wing.yaml
```

The geometry stage can generate the wing from `params/wing.yaml`, or use your own STL or STEP file. Name the file with a `cad_file` key in the spec YAML, or give it as a `cad` or `mesh` input instead of `spec`. STEP files are tessellated at `standard` quality unless you set `tessellation_quality`.

## Run it

```bash
cd my-wing
talos run --profile fast
talos run --profile cfd --commit "CFD baseline"
```

For the CFD profile, the aero stage:

1. Writes a new case. It scales the surface to metres, sizes the domain from the bounding box, and sets the inflow along +X with lift measured along +Z.
2. Runs `blockMesh`, `surfaceFeatureExtract`, `snappyHexMesh -overwrite` and `checkMesh`. If `checkMesh` reports failed checks, maximum non-orthogonality of 65 or more, or maximum skewness of 4 or more, the stage stops before solving.
3. Initializes with `potentialFoam`, then runs `simpleFoam` with k-ω SST. With `n_procs` greater than 1, it wraps the solve in `decomposePar`, `mpirun -np N … -parallel` and `reconstructPar`.
4. Samples surfaces and slices, and reads the force coefficients.

The CLI prints the stage table, gates and ATR total when the run finishes. It does not stream solver output. For live residuals, start the run from the Workbench.

:::caution
Each container step (meshing, then solving) currently stops after one hour. Choose a mesh preset and iteration count that fit, or use a worker with more cores.
:::

## Tune the case

Add parameters to the aero stage. The fast worker ignores the ones it does not use.

```yaml
  aero:
    params:
      velocity_ms: 25.0
      ride_heights_mm: [25, 35, 45]
      yaw_angles_deg: [0, 5]
      mesh_preset: coarse        # coarse | standard (default) | fine
      n_procs: 4                 # MPI ranks; capped at cpus
      cpus: 4
      memory_gb: 8
      max_iterations: 500
      domain_mode: full          # or half_car_y0
      moving_ground: true
      stl_units: auto            # auto | mm | cm | m | in
```

- **Presets** set block resolution, surface and wake refinement, boundary layers and snappyHexMesh's global cell limit. `coarse` adds no layers and allows up to 0.5 M cells. `standard` adds 3 layers and allows up to 2 M. `fine` adds 5 layers and allows up to 5 M. `add_layers` and `n_layers` override the layer settings.
- **`half_car_y0`** puts a symmetry plane at Y = 0, with the domain on the +Y side, and halves the reference area. Supply only the +Y half of the model.
- **`moving_ground: false`** switches the ground from moving at freestream speed to a stationary no-slip wall.
- **`stl_units: auto`** treats a surface whose largest bounding-box span exceeds 10 units as millimetres, and otherwise as metres. Set the unit explicitly if the model is unusually small or large.
- **Coefficients** use the surface's X extent as reference length and X × Y extent as reference area. Talos reports the mean Cl and Cd over the last 50 force samples. Negative Cl is downforce. Compare coefficients only between geometries with comparable reference extents.

Parameters are part of the stage's cache key. Changing one reruns the aero stage and everything downstream, and adding them also changes the fast profile's key once.

## Read the results

`build/aero_polar.json` records the image, case metadata (preset, domain, scale, reference area), `checkMesh` quality and force coefficients. `build/residuals.json` holds the residual and force histories. Gates can use the metrics `cl`, `cd`, `l_over_d`, `converged`, `residual_p_final`, `mesh_cells`, `max_non_orthogonality` and `max_skewness`.

The Workbench shows a 3D surface coloured by Cp, p, |U| or wall shear stress, with wake slices, when the stage declares a `surface_field` output. Every declared output must be written, and the fast worker does not write that one. Declare `surface_field` only on a stage that always runs OpenFOAM.

## Live telemetry and ad-hoc studies

Runs started from the Workbench stream the solver log, a log-scale residual chart and Cl/Cd histories over a WebSocket as the solver iterates.

You can also run CFD without editing `talos.yaml`. These options appear when the server has the `openfoam` plugin:

- On an STL or STEP model page, **Run CFD on this model** sets speed, iterations, resources, mesh preset, symmetry and units. Results, including `surface_field.json`, go to `results/cfd/<model name>/`.
- On an OpenFOAM case directory, **Run this case** runs `Allrun` if present. Otherwise it runs the detected sequence from the case's dictionaries and the `application` in `controlDict`, using MPI when `decomposeParDict` exists and more than one process is requested.

Both options can save their outputs to a new branch. **Run CFD on this model** needs Docker on the server, enabled with `talos serve … --allow-docker-workers`, or a connected worker. **Run this case** currently needs Docker on the server.

## Gates, caching and lineage

The example's `solver_converged` gate requires `metrics.converged == true and metrics.residual_p_final < 1e-4`. A run counts as converged when the final pressure residual is below 1e-4 and the standard deviations of Cl and Cd over the averaging window are below 0.015 and 0.008. A failing gate makes `talos run` exit non-zero. With `--commit`, the snapshot is still recorded along with its gate summary.

Each stage is cached by its inputs, parameters and the worker's pinned solver digest. When you switch OpenFOAM images, set `docker_image` as a stage parameter so the change invalidates the cache. Rerunning unchanged inputs reports `CACHE HIT`, and switching back to `--profile fast` reuses earlier fast results. Trace any output with:

```bash
talos lineage build/aero_polar.json
```

See [Pipelines & caching](/handbook/pipelines/).

## Where the solver runs, and what it costs

On a workstation, containers get the `cpus` and `memory_gb` you set. A Workbench server limits each container to 4 CPUs and 8 GB by default, and remote workers apply their own limits. See [Distributed compute](/modelling/distributed-compute/).

Each computed stage adds ATR compute units. An OpenFOAM stage costs `max(0.05, cells / 1e6 × iterations / 500 × 0.4)`, and cache hits cost nothing. `budgets.run_max_atr_units` (default 5.0) caps a run, and `budgets.agent_max_atr_units` caps agent runs. Talos checks the total after each computed stage and stops the run once it is exceeded. `--max-atr` overrides the cap for one run, and `talos audit summary` shows usage by actor.

## Related

- [CFD & LapSim](/handbook/solvers/)
- [Aero to lap time](/modelling/aero-to-laptime/)
- [Audit & agents](/handbook/audit/)
- [CLI reference](/reference/cli/)
