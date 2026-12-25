---
title: CFD & 3D modelling engineers
description: Task guides for engineers who version CAD and meshes, review geometry changes, and run OpenFOAM and lap-time studies with TalosCI.
sidebar:
  order: 1
---

These guides are for engineers who produce or consume geometry: CAD modellers exporting STL and STEP, CFD engineers who mesh and solve, and vehicle engineers who turn aero numbers into lap time. They describe what to run and what to check. The [Engineering handbook](/handbook/) explains how each piece works internally.

## What TalosCI does for geometry and simulation work

Most version control tools treat a CAD export or a volume mesh as an opaque binary. Every re-export looks like a complete change, nobody can tell whether the shape moved, and results drift away from the geometry that produced them. TalosCI addresses those problems directly:

- **Exact restores.** Every committed file is restored byte for byte, whatever codec stored it.
- **Shape-aware diffs.** For binary STL, Talos separates file identity from canonical geometry. It reports whether a revision is only a re-export, and when the shape did change it estimates surface deviation in millimetres.
- **Storage that understands the file.** Spatial storage for binary STL and renumbering-proof storage for STEP are on by default. You can also have Talos [unpack compressed CAD and simulation files](/handbook/raw/#let-file-structure-guide-the-cuts). Other opt-in codecs can store AFLR3 UGRID volume meshes and successive OpenFOAM `polyMesh` revisions more compactly, and fall back to ordinary chunks when they would not help.
- **Traceable results.** A `talos.yaml` pipeline records each geometry, aero, aero-map and lap-sim result as a derivation keyed on its exact inputs, parameters and solver. Unchanged stages are reused, and any output can be traced back to its source.
- **One place to review.** The Workbench shows two revisions side by side with deviation overlays, and pull requests with comments pinned to 3D coordinates. The simulation plugins add live CFD residuals and synchronized lap replays.

## Choose a starting path

| If you need to… | Install | Start with |
| --- | --- | --- |
| Version CAD exports and meshes | Base VCS, plus `cad` for STEP/IGES previews | [Models and formats](/modelling/models-and-formats/) |
| Review design changes with a team | `server` (Workbench) | [Geometry review](/modelling/geometry-review/) |
| Run OpenFOAM from versioned geometry | `openfoam`, plus OpenFOAM 2406 | [CFD workflow](/modelling/cfd-workflow/) |
| Turn aero results into lap time | `motorsport` (adds `aero`, `lapsim` and `openfoam`) | [Aero to lap time](/modelling/aero-to-laptime/) |
| Solve on a lab workstation or Slurm cluster | `server` and `openfoam` on the host, `openfoam` on each worker | [Distributed compute](/modelling/distributed-compute/) |

The `aero`, `lapsim`, `openfoam` and `motorsport` components are separate plugins that you [build once](/start/installation/#simulation-plugins) before installing. [Installation](/start/installation/) explains how to select components, and the [first repository guide](/start/first-repository/) covers `init`, `add` and `commit`. The guides below assume you have a repository.

:::tip
To see the whole chain without installing OpenFOAM, install `motorsport`, initialize the Formula Student example with `talos init ./my-wing --example fsae-rear-wing` and run `talos run --profile fast`. The fast profile uses NeuralFoil rather than CFD.
:::

## Guides in this section

1. [Models and formats](/modelling/models-and-formats/): which CAD and mesh files Talos stores losslessly, what is only a display tessellation or preview, how to inspect stored meshes, and the unit and axis conventions.
2. [Geometry review](/modelling/geometry-review/): branch, commit, compare geometry across branches, pin review comments to 3D coordinates, and know when a diff is only presentation.
3. [CFD workflow](/modelling/cfd-workflow/): run snappyHexMesh and simpleFoam from `talos.yaml`, tune mesh presets and MPI, read residuals and fields, and use gates, caching and budgets.
4. [Aero to lap time](/modelling/aero-to-laptime/): connect NeuralFoil or CFD results through the aero map to the Rust lap simulator, import tracks, compare traces and generate report packs.
5. [Distributed compute](/modelling/distributed-compute/): host the Workbench and send CFD to Docker or Slurm workers over outbound HTTPS.

## Related

- [Engineering handbook](/handbook/)
- [CLI quick reference](/handbook/reference/)
- [CLI reference](/reference/cli/)
