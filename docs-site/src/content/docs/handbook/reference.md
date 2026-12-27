---
title: CLI quick reference
description: The shortest path through a rear-wing example and a command map for the most common questions.
sidebar:
  order: 16
---

To explore a complete example with the [motorsport plugins](/start/installation/#simulation-plugins) installed, create the rear-wing project and record its baseline. The fast profile runs without an OpenFOAM installation.

```bash
talos init ./my-wing --example fsae-rear-wing
cd my-wing
talos run --profile fast --commit "Baseline rear wing"
talos branch feat/high-df
talos checkout feat/high-df
# Edit the flap angle in params/wing.yaml.
talos run --profile fast --commit "Higher flap angle"
talos diff main feat/high-df --heatmap
talos audit verify
```

## Find the right layer

**What changed?** — `talos status` for the workspace. `talos diff A B` for snapshots.

**How is it stored?** — `talos mesh inspect PATH` shows the layout. `talos mesh verify PATH` checks recovery.

**Where is it?** — `talos hydrate PATH` materializes a lazy file. `talos remote --help` lists remote options.

**What ran?** — `talos gpu` reports GPU permission, backend and plugin configuration. Use an explicit `--gpu` request for actual dispatch counts. `talos lineage PATH` explains an output’s dependencies.

**What can I remove?** — `talos gc --dry-run` previews unreachable data before collection.

To reproduce the full GPU comparison from this source checkout, use the Colab CLI with Google Application Default Credentials and run:

```bash
COLAB_AUTH=adc COLAB_GPU=T4 bash research/benchmarks/colab_gpu.sh --polymesh
```

The launcher builds Talos on a disposable VM and downloads the public meshes there. The times describe files already local to that VM. For the separate UGRID comparison, omit `--polymesh`.

<span class="source-note">TalosCI · Engineering handbook · Car rendered from AutoCFD5 DrivAer 2b boundary data.</span>
