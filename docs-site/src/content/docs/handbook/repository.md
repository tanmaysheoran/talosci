---
title: Repository model
description: How snapshots, trees, artifacts, layouts and chunks fit together, and what changes when you edit a file.
sidebar:
  order: 2
---

Start with `talos init`. It creates a hidden `.talos/` directory next to the files you edit. Your working directory is mutable. The objects recording a particular revision are immutable.

## Follow one path through history

<div class="tree not-content">
  <div><b>HEAD → main</b><span>Which revision am I on?</span></div>
  <div><b>Snapshot</b><span>Parents, tree, author, message, derivations and gates</span></div>
  <div><b>Tree</b><span>Maps case/constant/polyMesh/points to an artifact</span></div>
  <div><b>Artifact</b><span>File kind, size, content hash and semantic metadata</span></div>
  <div><b>Layout</b><span>How to reconstruct those bytes from the store</span></div>
  <div><b>Chunks</b><span>The actual data, shared across revisions</span></div>
</div>

The jump from artifact to layout is a lookup by content hash. An artifact doesn’t embed a list of chunks. That is what lets a storage representation change without forcing a new history or invalidating an unchanged simulation input.

## What changes when you edit a file?

`add` reads and stages the version on disk now. Edit it again and the later change stays outside the staged snapshot until you add it again. `commit` applies staged changes to the parent tree and records a new snapshot. A branch is a movable name for a snapshot. Two branches can share the same parents and most of the same objects.

On a merge, the shared ancestor tells Talos which side edited which path. Structured configuration can be compared by key. Two conflicting CAD changes need an explicit choice: combining text records in an indexed geometry file can silently reconnect the wrong vertices. A path lock coordinates edits before they conflict.

<span class="source-note">crates/talos-core/src/{repo,objects,index}/mod.rs</span>
