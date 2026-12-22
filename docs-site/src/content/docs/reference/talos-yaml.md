---
title: talos.yaml
description: The pipeline file format for profiles, stages, inputs, budgets and regression gates.
sidebar:
  order: 4
---

`talos.yaml` at the repository root describes the simulation pipeline. Talos validates it before running, orders stages by dependencies, resolves `@profile.<key>` references for the selected profile, and evaluates gates after stages produce metrics.

## Example

```yaml
version: 1
project:
  name: fsae-2026-rear-wing
  regulation_profile: fsae-2026

budgets:
  run_max_atr_units: 5.0
  agent_max_atr_units: 1.0
  monthly_atr_cap: 50.0

profiles:
  fast:
    aero_worker: neuralfoil_vlm
    circuits: [fsae_skidpad, fsae_accel_75m, fsae_autocross, fsae_endurance]
  cfd:
    aero_worker: openfoam_simplefoam
    circuits: [fsae_skidpad, fsae_accel_75m, fsae_autocross, fsae_endurance]

stages:
  geometry:
    worker: talos.workers.geometry
    inputs:
      spec: params/wing.yaml
    outputs:
      mesh: build/rear_wing.stl
      report: build/geometry_check.json

  aero:
    worker: "@profile.aero_worker"
    depends_on: [geometry]
    inputs:
      mesh: geometry.mesh
      spec: params/wing.yaml
    params:
      velocity_ms: 25.0
      ride_heights_mm: [25, 35, 45]
      yaw_angles_deg: [0, 5]
    outputs:
      polar: build/aero_polar.json
      residuals: build/residuals.json

  aero_map:
    worker: talos.workers.aero_map
    depends_on: [aero]
    inputs:
      polar: aero.polar
      vehicle: params/vehicle.yaml#chassis_aero
    outputs:
      map: build/aero_map.json

  lap_sim:
    worker: talos.workers.lapsim_rust
    depends_on: [aero_map]
    inputs:
      aero_map: aero_map.map
      vehicle: params/vehicle.yaml
    params:
      circuits: "@profile.circuits"
    outputs:
      results: build/lap_results.json
      traces: build/lap_traces.parquet

gates:
  - name: solver_converged
    stage: aero
    assert: "metrics.converged == true and metrics.residual_p_final < 1e-4"
    severity: fail

  - name: weighted_lap_improvement
    stage: lap_sim
    compare_to: main
    assert: "delta.weighted_lap_time_s <= 0.0"
    severity: fail
```

This is a shortened version of the Formula Student example. Its workers come from the simulation plugins. To get the complete file, install the `motorsport` component and run `talos init ./my-wing --example fsae-rear-wing`, or use `f1-rear-wing` for the F1 version.

## Top-level fields

| Field | Required | Meaning |
| --- | --- | --- |
| `version` | No (defaults to `1`) | Pipeline format version |
| `project` | No | Project name, regulation profile and optional custom regulation rules. The motorsport plugin applies the regulations |
| `budgets` | No | Compute caps for runs, agents and the month |
| `profiles` | No | Named sets of values substituted with `@profile.<key>` |
| `stages` | Yes | Map of stage name to stage definition |
| `gates` | No | Regression checks evaluated against stage metrics |

## Stages

| Field | Required | Meaning |
| --- | --- | --- |
| `worker` | Yes | Name of a worker registered by an installed plugin, for example `talos.workers.geometry` or `@profile.aero_worker` |
| `depends_on` | No | Explicit stage dependencies |
| `inputs` | No | Map of input name to a repository path or `<stage>.<output>` reference |
| `params` | No | Parameters passed to the worker and included in the cache key |
| `outputs` | No | Map of output name to workspace path |

An input value such as `geometry.mesh` refers to the `mesh` output of the `geometry` stage and creates an implicit dependency. A path with a `#section` suffix, such as `params/vehicle.yaml#chassis_aero`, selects a section for cache lookup while keeping the full file as provenance input. Folder inputs are represented by a manifest.

Correct cache reuse depends on declaring every input that affects a stage’s result. See [Pipelines & caching](/handbook/pipelines/) for how cache keys, derivations and restores work.

## Profiles

Profiles let one pipeline run in different modes:

```bash
talos run --profile fast
talos run --profile cfd
```

Any string value beginning with `@profile.` is replaced by the matching key from the selected profile, including inside lists and maps. `--profile` defaults to `fast`. Selecting a profile whose worker is not installed fails before any stage runs, with the component to add.

## Budgets

| Field | Default | Meaning |
| --- | --- | --- |
| `run_max_atr_units` | `5.0` | Default cap for a pipeline run |
| `agent_max_atr_units` | `1.0` | Cap for agent-initiated compute |
| `monthly_atr_cap` | `50.0` | Monthly cap tracked in the audit ledger |

`talos run --max-atr <units>` overrides the run cap for a single invocation.

## Gates

| Field | Required | Meaning |
| --- | --- | --- |
| `name` | Yes | Gate identifier shown in run results and reports |
| `stage` | Yes | Stage whose metrics are checked |
| `assert` | Yes | Boolean expression over metrics, deltas, compute and budgets |
| `severity` | No | `fail` (default) or `warn` |
| `compare_to` | No | Baseline revision used to compute `delta` values |

A gate can pass, warn, fail or be skipped. Snapshots can reference derivations and summarize gate outcomes; `talos lineage` and MCP tools can explain which stage or metric caused a failure. See [Audit & agents](/handbook/audit/).
