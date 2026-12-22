---
title: Create your first repository
description: Record a first snapshot, branch, compare revisions, and run the Formula Student rear-wing example.
sidebar:
  order: 3
---

This walkthrough assumes `talos` is available on your `PATH`. If you are working from a source checkout, set `talos="$PWD/.venv/bin/talos"` in each shell and use `"$talos"` instead.

## Record a first snapshot

```bash
talos init ./my-model
cd my-model
printf 'length_mm: 100\n' > dimensions.yaml
talos add dimensions.yaml
talos commit -m "Record model dimensions"
talos checkout main
```

`talos init` creates the hidden `.talos/` repository beside your files. Your files remain ordinary files on disk. `talos add` stages the version currently on disk; `talos commit` records the staged tree as an immutable snapshot and advances the current branch.

Check what state the workspace and history are in at any point:

```bash
talos status
talos log
```

## Branch and compare

Create a branch for a design change, edit a file, and record a second snapshot:

```bash
talos branch feat/higher-flap
talos checkout feat/higher-flap
# Edit dimensions.yaml or any staged inputs.
talos add .
talos commit -m "Increase flap angle"
talos diff main feat/higher-flap
```

For geometry files, add `--heatmap` to request the 3D deviation view:

```bash
talos diff main feat/higher-flap --heatmap
```

The diff separates byte identity from shape: a new STL header or reordered triangles can change the file while leaving canonical geometry unchanged. See [Geometry & diffs](/handbook/diffs/) for how the deviation estimate is produced.

## Run the rear-wing example

The Formula Student example connects geometry, aero, an aero map and lap simulation. The `fast` profile uses NeuralFoil screening and does not need OpenFOAM.

The example and its solvers come from the simulation plugins. [Build the plugin packages](/start/installation/#simulation-plugins) once, then:

```bash
# From a source checkout:
uv sync --locked --no-dev --extra motorsport

talos init ./my-wing --example fsae-rear-wing
cd my-wing
talos run --profile fast --commit "Baseline rear wing"
talos branch feat/high-df
talos checkout feat/high-df
```

Edit the flap angle in `params/wing.yaml`, then rerun and compare:

```bash
talos run --profile fast --commit "High-downforce flap"
talos diff main feat/high-df --heatmap
talos audit verify
talos report main feat/high-df --fsae-design --html --out fsae-design-pack.html
```

Use `--example f1-rear-wing` for the F1 starter. The `cfd` profile uses the OpenFOAM worker instead of the fast aero worker and needs OpenFOAM available separately.

## Open the Workbench

Install the `server` extra, build the React frontend, and launch the local UI. Add `--extra motorsport` to keep the rear-wing example's plugins, which also add lap replay and aero metrics to the Workbench:

```bash
uv sync --locked --no-dev --extra server
npm --prefix web ci
npm --prefix web run build
uv run --no-sync talos ui --open
```

To host multiple projects:

```bash
uv run --no-sync talos serve --data ./talos-data --host 127.0.0.1 --port 8080
```

For accounts, single sign-on and HTTPS, follow the repository’s [deployment guide](https://github.com/tanmaysheoran/talosci/blob/main/docs/DEPLOYMENT.md).

## Where to go next

- [Core concepts](/start/concepts/) — the model behind snapshots, layouts, derivations and gates.
- [CFD & 3D modelling](/modelling/) — models, formats, design review and solver workflows.
- [CLI reference](/reference/cli/) — commands grouped by task.
