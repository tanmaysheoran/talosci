---
title: Geometry & diffs
description: How Talos separates byte identity from shape change, estimates surface deviation with Hausdorff sampling, and previews CAD files.
sidebar:
  order: 11
---

“Did the bytes change?” and “Did the shape move?” are different questions. A new STL header changes file identity. Reordering the triangles can change every raw chunk. Both can leave the canonical geometry unchanged.

![TalosCI branch comparison showing a surface heatmap, aero measurements and regression gates](/media/shot-compare.jpg)

## From triangle changes to a heatmap

For compatible mesh cells, Talos skips identical cells and compares the remaining triangles as multisets. For a geometric distance estimate, it samples changed surfaces in both directions, up to 4,096 samples each way. A bounding-volume hierarchy lets the search skip groups of triangles too far away to matter.

The largest sampled nearest-surface distance estimates symmetric Hausdorff deviation. The mean and 95th percentile tell you whether a large deviation is widespread. A sample can miss a small feature. Only the byte check establishes exact file recovery.

Workbench can tessellate STEP and IGES for inspection using OpenCASCADE, show assembly parts and preview OBJ and PLY. Tessellation produces a display surface, while the original CAD file stays in the store. For YAML inputs, comparing values by key can make a flap-angle change easier to spot than a line diff.

<span class="source-note">crates/talos-core/src/{geom/mod,mesh/diff}.rs · python/talos_ci/cad_tools.py</span>
