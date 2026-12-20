---
title: CLI reference
description: TalosCI commands grouped by task, with the options you are most likely to need and links to deeper guides.
sidebar:
  order: 2
---

Run `talos <command> --help` for the complete option list of any command. Commands that depend on an optional component say which extra they need.

## Install and inspect the installation

| Command | Purpose |
| --- | --- |
| `talos version` | Print TalosCI and Rust core versions |
| `talos install [components...]` | List optional components or add them to an installed copy |
| `talos update` | Update TalosCI and keep the installed components |
| `talos gpu [--build]` | Show GPU preference, compiler and CUDA cache status |
| `talos config` | Manage identity, GPU preferences and repository mesh codecs |

```bash
talos install
talos install cad mcp
talos update
talos gpu
```

## Repository history

| Command | Purpose |
| --- | --- |
| `talos init [path] [--example fsae-rear-wing\|f1-rear-wing] [--offline]` | Initialize a `.talos/` repository |
| `talos status [--json]` | Show workspace state, active CAD locks and lazy artifacts |
| `talos add <paths...>` | Chunk, classify, encode and stage workspace files |
| `talos commit -m "message"` | Record staged changes as an immutable snapshot |
| `talos log` | Display snapshot history |
| `talos branch` | List, create or delete branches |
| `talos checkout <revision>` | Materialize a snapshot into the workspace |
| `talos hydrate <paths...>` | Materialize lazy artifacts on demand |
| `talos diff <rev_a> <rev_b> [--heatmap] [--json]` | Compare YAML values and geometry between snapshots |
| `talos merge <branch>` | Structured three-way merge for YAML/JSON; explicit conflict flow for CAD |
| `talos resolve <path>` | Resolve a binary CAD or structured config conflict |
| `talos lock <path>` / `talos unlock <path>` | Coordinate edits to a shared binary CAD file |
| `talos gc [--dry-run]` | Remove unreachable chunks, objects and snapshots |

Useful `add` options:

| Option | Effect |
| --- | --- |
| `--encoding auto\|raw-cdc` | Use eligible specialized codecs, or force the raw chunking path |
| `--lazy` | Mark the staged artifact for lazy hydration |
| `--gpu` / `--no-gpu` | Override `compute.gpu` for this command |
| `--json` | Emit structured output |

```bash
talos add case/constant/polyMesh --encoding raw-cdc
talos diff main feat/high-df --heatmap
talos gc --dry-run
```

## Mesh inspection

| Command | Purpose |
| --- | --- |
| `talos mesh inspect <path>` | Show the stored layout for a mesh artifact |
| `talos mesh verify <path>` | Verify recovery of the stored artifact |
| `talos mesh canonicalize <in_stl> <out_stl>` | Write a canonicalized STL representation |
| `talos mesh preview <path> --out <file>` | Produce a boundary preview without replacing the committed mesh |
| `talos mesh bench <path>` | Benchmark mesh codec paths |

`mesh verify` and the mesh commands accept `--gpu` / `--no-gpu` where applicable. See [Models and formats](/modelling/models-and-formats/) and the codec chapters in the [Engineering handbook](/handbook/).

## Pipelines, solvers and provenance

| Command | Purpose |
| --- | --- |
| `talos run [--profile fast\|cfd] [--commit "message"]` | Execute the `talos.yaml` pipeline |
| `talos lineage <artifact_or_hash>` | Trace provenance backward and forward through derivations |
| `talos circuits` | List built-in F1 and Formula Student circuits |
| `talos report <base> <head>` | Generate a Markdown or HTML engineering report |
| `talos audit verify` | Recompute the audit ledger hash chain |
| `talos audit summary` | Inspect compute attribution and event totals |

`run` options include `--actor human|ci|agent` for attribution and `--max-atr <units>` to override the run compute budget for one invocation.

```bash
talos run --profile fast --commit "Baseline rear wing"
talos lineage build/lap_results.json
talos report main feat/high-df --fsae-design --html --out pack.html
talos audit verify
```

## Remotes, Workbench and workers

| Command | Purpose |
| --- | --- |
| `talos remote add\|list\|remove` | Manage local/NFS, S3/R2/MinIO or Talos HTTP remotes |
| `talos push` / `talos pull` / `talos clone` | Exchange reachable objects, chunks and refs |
| `talos login` / `talos logout` / `talos whoami` | Manage saved server tokens and commit identity |
| `talos ui [--open]` | Launch the local Workbench |
| `talos serve --data <dir>` | Host multiple projects with the server API |
| `talos worker start --server <url>` | Run a Docker or Slurm compute worker |
| `talos server user add <name>` | Create a hosted server user |

Workbench, `serve`, `export-demo` and host user management require the `server` extra. `worker start` requires `ci`. See [Distributed compute](/modelling/distributed-compute/) and [Workbench & API](/development/workbench-and-api/).

## AI agents

| Command | Purpose |
| --- | --- |
| `talos mcp serve [--transport stdio\|http] --repo <path>` | Start the guarded Model Context Protocol server |

The MCP server requires the `mcp` extra. See [Plugins and MCP](/development/plugins-and-mcp/) and [Audit & agents](/handbook/audit/).
