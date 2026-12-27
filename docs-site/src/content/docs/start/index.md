---
title: Start here
description: The shortest path from installing TalosCI to recording a model, running a pipeline and reviewing a change.
sidebar:
  order: 1
---

TalosCI is version control built for engineering files. It keeps your working directory ordinary, stores revisions in a local `.talos/` repository, and understands the formats where line-based diffs stop being useful: binary STL, AFLR3 UGRID meshes and OpenFOAM `polyMesh` directories.

You can use the VCS on its own, add simulation pipelines and solver plugins when you need them, or open the browser Workbench for model views and review.

## Three ideas to keep in mind

**The working directory is yours.** `talos add` stages the files as they are on disk now. `talos commit` records a snapshot of the staged tree. Editing a file after `add` does not change that snapshot until you add it again.

**Files have identity; layouts have recipes.** A file’s identity is the BLAKE3 hash of its original bytes. A layout describes how to reconstruct those bytes from chunks, using raw content-defined chunking or a lossless codec. That separate layer lets Talos change storage without changing history.

**A pipeline is part of the record.** Stages declared in `talos.yaml` consume named inputs and produce outputs. Talos records derivations, cache keys, metrics and gate results so a result can be traced back to the inputs that produced it.

## Pick a next step

- [Install TalosCI](/start/installation/) — one-line installer or a source checkout.
- [Create your first repository](/start/first-repository/) — commit a model, branch, and run the rear-wing example.
- [Core concepts](/start/concepts/) — snapshots, derivations, codecs and review in one place.

If you already know the basics:

- [CFD & 3D modelling guides](/modelling/) for model files, geometry review, OpenFOAM and lap-time workflows.
- [Software development guides](/development/) for setting up the codebase and extending it.
- [Engineering handbook](/handbook/) for how storage, codecs, GPU acceleration and caching work underneath.
