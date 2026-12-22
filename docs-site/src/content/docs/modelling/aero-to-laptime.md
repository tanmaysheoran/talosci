---
title: Aero to lap time
description: How NeuralFoil and OpenFOAM results flow through the aero map into the Rust quasi-steady lap simulator, how to use built-in and imported tracks, and how to compare laps and produce report packs.
sidebar:
  order: 5
---

A downforce gain matters only if it makes the car faster on the circuits you race. The example pipeline connects four stages, `geometry → aero → aero_map → lap_sim`, so that every change to the wing or vehicle produces lap times you can compare against the baseline.

The first three stages come from the motorsport plugin and the last from the lap simulation plugin. [Build the plugin packages](/start/installation/#simulation-plugins), then install and run the example:

```bash
uv sync --locked --no-dev --extra motorsport
talos init ./my-wing --example fsae-rear-wing     # or --example f1-rear-wing
cd my-wing
talos run --profile fast --commit "Baseline rear wing"
```

## Stage 1: aero

**Fast (`neuralfoil_vlm`).** NeuralFoil predicts two-dimensional section behaviour. The worker then applies finite-wing (lifting-line) and endplate corrections, multi-element slot interaction, ground effect with ride height, and yaw sensitivity. It evaluates every combination of `ride_heights_mm` and `yaw_angles_deg` at `velocity_ms`, so the polar is a true grid. Metrics include `cl`, `cd`, `l_over_d`, `downforce_n`, `drag_n` and `analysis_confidence`. The stage reports `converged` when the lowest confidence across the grid exceeds 0.35.

**CFD (`openfoam_simplefoam`).** One OpenFOAM solve gives one operating point. Talos writes that single Cl and Cd into every cell of the ride-height and yaw grid and marks the polar `grid_source: "cfd_single_point"`.

:::caution
A CFD-profile lap time therefore has no ride-height or yaw sensitivity from the wing itself. Use the fast profile to compare sensitivity trends, and CFD to check the operating point. [CFD workflow](/modelling/cfd-workflow/) covers the CFD setup.
:::

## Stage 2: aero map

`talos.workers.aero_map` adds the wing polar to the rest of the car's aerodynamics, defined under `chassis_aero` in `params/vehicle.yaml`. That section sets reference area, static and minimum ride height, squat per kN, the front and rear base lift coefficients, the base drag coefficient, and `rear_wing_rear_axle_share`. The stage builds full-car `cl_grid`, `cd_grid` and `front_balance_grid` over the same ride heights and yaw angles. Negative CL is downforce.

The example's `aero_balance_window` gate warns when `front_balance_pct` falls outside 43–47 %.

## Stage 3: lap simulation

`talos.workers.lapsim_rust` runs the Rust quasi-steady G-G-V solver on each circuit in the profile. It reads the vehicle from the `vehicle`, `tires`, `powertrain` and `brakes` sections of `params/vehicle.yaml`. It writes:

- `build/lap_results.json`, with lap time, sector times, top, minimum and average speed, and peak lateral, acceleration and braking g for each circuit, plus a weighted lap time;
- `build/lap_traces.parquet`, a distance-based trace per circuit with `distance_m`, `x_m`, `y_m`, `speed_ms`, `ax_g`, `ay_g`, `downforce_n`, `drag_n`, `throttle` and `brake`.

The weighted lap time counts autocross and endurance twice and every other circuit once. Override this with a `circuit_weights` map in the stage's `params`.

### Edit the vehicle without rerunning aero

The aero map takes `params/vehicle.yaml#chassis_aero` as its input, so its cache key depends only on that section. After a tire change, only `lap_sim` reruns:

```bash
# edit tires.mu0 in params/vehicle.yaml
talos run --profile fast
```

The geometry, aero and aero map stages report `CACHE HIT`. [Pipelines & caching](/handbook/pipelines/) explains section keys.

## Choose circuits

Built-in circuits are compiled into the lap simulator: `fsae_skidpad`, `fsae_accel_75m` (alias `fsae_accel`), `fsae_autocross`, `fsae_endurance`, `monza`, `spa` and `monaco`. List them with `talos circuits`, and select them per profile:

```yaml
profiles:
  fast:
    aero_worker: neuralfoil_vlm
    circuits: [fsae_skidpad, fsae_accel_75m, fsae_autocross, fsae_endurance]
```

### Import your own track

Commit the track file and declare it as the stage's `track` input:

```yaml
  lap_sim:
    inputs:
      aero_map: aero_map.map
      vehicle: params/vehicle.yaml
      track: tracks/home_circuit.gpx
```

Supported formats:

- **GPX:** track, route or waypoints with at least 4 points.
- **CSV with a header row:**
  - GPS columns `lat` and `lon` (`latitude`, `longitude`, `lng` also accepted);
  - metric columns `x_m` and `y_m` (`x`/`y`, `east_m`/`north_m`, `pos_x`/`pos_y`);
  - distance with curvature or radius, for example `distance_m` with `kappa`, `curvature` or `radius_m`.
- **JSON or YAML** containing a track specification.

GPS points are projected to a local plane in metres. Imported GPX and CSV tracks are treated as closed loops. For a point-to-point layout, write a JSON or YAML specification with `closed_loop: false` and, if needed, `standing_start: true`. The track is named after the file stem.

:::note
A repository path inside `circuits` also works, but only the path string enters the cache key. Declaring the file as the `track` input makes Talos rerun the stage when the track changes.
:::

## Compare laps

```bash
talos branch feat/high-df
talos checkout feat/high-df
# edit flap.aoa_deg in params/wing.yaml
talos run --profile fast --commit "High-downforce flap"
talos diff main feat/high-df
```

The example's `weighted_lap_improvement` gate compares against `main` and fails when the weighted lap time gets worse. The gate is skipped until `main` has a lap-sim result.

In the Workbench, with the `lapsim` plugin on the server, open **Compare → Replay** to play both revisions together on any circuit that has stored traces. The view offers playback from 0.25× to 8×, a scrubber, and the time gap at the same distance. A track map coloured by gain and loss, a chart of speed with cumulative time delta, and the G-G envelope follow the playback position. Traces are aligned by distance, so the replay shows where on the lap each design gains or loses time.

![Two-branch synchronized lap replay with track map, speed trace and G-G envelope](/media/shot-replay.jpg)

Replay and reports read `build/lap_traces.parquet`, `build/lap_results.json` and `build/geometry_check.json` from committed snapshots. Keep those output paths and run with `--commit`. To let teammates replay your branch, publish it with `talos push`; they fetch it with `talos pull`.

## Report packs

```bash
talos report main feat/high-df                                    # Markdown review
talos report main feat/high-df --fsae-design                      # FSAE design brief
talos report main feat/high-df --fsae-design --html --out fsae-design-pack.html
```

These come from the `aero` extra. Without it, `talos report` writes a generic review of parameters, geometry, gates and stage metrics, and `--fsae-design` and `--html` report the missing component.

The HTML pack is self-contained and printable. The **Report** view on the Workbench compare page shows the engineering review and FSAE brief for the selected revisions, and can download either as Markdown.

## Run LapSim on its own

The `talosci-lapsim` package runs without the Talos VCS. From the environment where you installed it:

```bash
talos-lapsim circuits
talos-lapsim simulate request.json        # or "-" to read standard input
```

A request contains exactly one of `circuit`, `circuits` (a list) or `track_spec`, a flat `vehicle` object (for example `mass_kg`, `tire_mu0`, `power_kw`, `max_wheel_force_n`, `v_max_gear_ms`) and an `aero_map` object, which may be empty. The Python API exports `builtin_circuits`, `simulate_lap`, `simulate_suite` and `simulate_custom_track`. [Installation](/start/installation/#lap-simulator-only) covers the standalone install.

## Related

- [CFD & LapSim](/handbook/solvers/)
- [CFD workflow](/modelling/cfd-workflow/)
- [Geometry review](/modelling/geometry-review/)
- [CLI reference](/reference/cli/)
