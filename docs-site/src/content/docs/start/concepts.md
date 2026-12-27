---
title: Core concepts
description: A compact mental model of TalosCI snapshots, content storage, lossless codecs, derivation pipelines and review.
sidebar:
  order: 4
---

TalosCI has a small vocabulary. Once these pieces are clear, the CLI, Workbench and handbook pages fit together.

## Repository and snapshots

`talos init` creates a `.talos/` directory beside your working files. Staging with `talos add` reads the current bytes on disk and prepares them for storage. `talos commit` turns the staged tree into an immutable **snapshot** with parents, a tree, author, message, and references to any derivations and gate results.

A **branch** is a movable name for a snapshot. Switching branches changes which snapshot you are working from; your files are materialized from the content store.

```text
HEAD → main → snapshot → tree → artifact → layout → chunks
```

The tree maps paths to artifacts. An artifact records file identity and metadata. Its layout explains how to reconstruct the exact original bytes from chunks. Chunks are content-addressed with BLAKE3 and shared across revisions. For the full explanation see [Repository model](/handbook/repository/) and [Content store](/handbook/store/).

## Why engineering files need more than raw chunking

Raw content-defined chunking (`raw-cdc`) works for any file and is the fallback for everything. Specialized codecs understand structure that survives re-export or renumbering:

| Format | Codec | What it uses |
| --- | --- | --- |
| Binary STL | `mesh-cells-v1` | Canonical triangle geometry, spatial cells, presentation streams |
| AFLR3 UGRID | `ugrid-v1` | Record structure in coordinates, connectivity and tags |
| OpenFOAM `polyMesh` | `polymesh-delta-v1` | A compatible previous mesh plus exact correction patches |
| STEP, and any other file if you turn it on | `adaptive-streams-v1` | Unpacked compressed data, relative STEP references, rearranged arrays of numbers |

STL and STEP storage are on by default. UGRID, OpenFOAM deltas and adaptive storage for other files are opt-in. Every specialized encoder falls back to raw storage when the transform is not eligible or does not save space. The handbook explains each one:

- [STL · Mesh cells](/handbook/stl/)
- [AFLR3 · UGRID](/handbook/ugrid/)
- [OpenFOAM · polyMesh](/handbook/foam/)
- [Adaptive storage](/handbook/raw/#let-file-structure-guide-the-cuts)
- [CPU, CUDA and Vulkan](/handbook/compute/)

## Geometry is not the same as bytes

A file hash changes when a header byte changes. Shape comparison asks a different question: which parts of the surface moved, and by how much? Talos reuses canonical geometry where possible and compares changed mesh cells to estimate symmetric surface deviation (Hausdorff distance). The original bytes are still preserved exactly. See [Geometry & diffs](/handbook/diffs/).

## Pipelines and derivations

`talos.yaml` describes stages with inputs, parameters, a worker and outputs. Workers come from installed plugins, such as the OpenFOAM or lap simulation plugin, or from a package you write. Running a profile evaluates those stages in dependency order. Each stage gets a cache key derived from the stage name, declared inputs, canonical parameters and solver digest. A cache hit can restore existing outputs; a miss runs the worker and records a **derivation** with metrics, actor and compute cost.

Declare every input that affects a stage’s answer. A selector such as `params/vehicle.yaml#chassis_aero` hashes just that section for lookup while keeping the complete input artifact for provenance. Regression **gates** evaluate metrics against expressions and baselines. See [Pipelines & caching](/handbook/pipelines/) and [CFD & LapSim](/handbook/solvers/).

## Review, provenance and agents

The Workbench puts snapshots, 3D views, pipeline runs and review comments in one place. Reviewers can compare geometry, pin a comment to a 3D location and check merge readiness. Plugins add force histories, aero metrics and lap traces. The audit ledger records events in a hash chain, and `talos audit verify` checks its internal consistency.

The MCP server exposes guarded engineering operations to compatible AI agents: inspect snapshots, explain gate failures, trace lineage and propose sweeps, within protected-branch and compute-budget limits. See [Workbench & review](/handbook/workbench/) and [Audit & agents](/handbook/audit/).
