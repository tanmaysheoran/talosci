---
title: Geometry review
description: A day-to-day design review workflow for CAD and STL changes, with branches, geometry diffs, deviation heatmaps, 3D-pinned comments and byte-exact restores.
sidebar:
  order: 3
---

This guide follows one design change from branch to merge, using a rear-wing STL as the example. The same steps apply to any part you export as binary STL. STEP and IGES files are versioned the same way, but `talos diff` measures geometry only for STL.

## File identity and canonical geometry

Talos tracks two separate identities for a binary STL stored with `mesh-cells-v1`:

- **File identity** is the hash of the exact bytes. Any change to the 80-byte header, triangle order, vertex rotation within a triangle, stored normals or attribute bytes gives a new file identity and a new revision.
- **Canonical geometry** is a hash over the set of canonically wound triangles. It ignores order, header, normals and attributes.

When two revisions have different bytes but the same canonical geometry, `talos diff` reports `Geometry identical (re-export / presentation only)`. This usually happens when a CAD tool re-exports an unchanged part. The `--json` output includes a `presentation_delta` with `header_changed`, `order_changed` and `normals_or_attrs_changed` to show what differed. Moving any vertex, even by one floating-point step, is a shape change.

:::note
Presentation-only detection needs both revisions stored as `mesh-cells-v1`. If either one fell back to `raw-cdc` (for example, a very small STL), the diff still measures deviation, but only identical bytes count as identical geometry. An ASCII STL gets no geometry diff at all, so convert it to binary first. Run `talos mesh inspect <path>` to check the encoding. See [Models and formats](/modelling/models-and-formats/).
:::

## 1. Branch and, if needed, lock

```bash
talos branch feat/gurney-flap
talos checkout feat/gurney-flap
talos lock cad/rear_wing.step -m "Gurney flap iteration"
```

Binary CAD cannot be merged line by line, so lock a shared STEP or STL before editing it. A lock records the owner, branch and reason. Until the lock is released, Talos refuses to stage that path for anyone else or from another branch. `talos status` lists active locks. When you are finished, run `talos unlock <path>`.

## 2. Stage and commit the export

```bash
talos add cad/rear_wing.stl
talos commit -m "Add 15 mm Gurney flap"
```

`talos add` prints the artifact kind, encoding and any fallback reason for each file. Set your identity once with `talos config --global user.name "…"` and `talos config --global user.email "…"`. Otherwise commits use a default author.

## 3. Compare on the command line

```bash
talos diff main feat/gurney-flap
talos diff main feat/gurney-flap --heatmap --json > wing-diff.json
```

For each changed STL, the diff reports:

- triangle counts before and after, with triangles added and removed;
- spatial cells reused out of the total, which shows how local the edit is;
- maximum, 95th-percentile and mean surface deviation in mm;
- the change in bounding-box size along X, Y and Z, and watertightness before and after.

Changed YAML and JSON parameters are listed with old value, new value and percentage change. Deviation is a sampled symmetric Hausdorff estimate, not an exhaustive distance field. `--heatmap` adds the sample points the Workbench uses for its colour overlay. [Geometry & diffs](/handbook/diffs/) explains the method.

## 4. Review in the Workbench

Start the Workbench with `talos ui`, or use your team's hosted server, then open **Compare** and choose the base and head revisions. The compare page has four views:

- **Review** shows changed files, parameter deltas and gate results.
- **Models** shows the two meshes as **Side by side**, **Swipe**, **Onion skin** or **Difference**. Difference colours the head surface by deviation. Stats show triangles, volume, frontal area, bounding-box change, deviation and cells reused.
- **Replay** plays stored lap traces from both revisions. It appears when the server has the `lapsim` plugin; see [Aero to lap time](/modelling/aero-to-laptime/).
- **Report** generates a written review of the change.

![Side-by-side model comparison between two branches](/media/shot-models-diff.jpg)

Hover over a surface in a single-model view or in **Difference** to read its X, Y and Z coordinates in mm. In **Difference**, the probe also reports the local deviation. On a CFD result, it reports the field value.

### Open a pull request and pin comments

When both revisions are branches, **Open PR** on the compare page creates a pull request into the base. In the pull request conversation, a comment can name a file path and a 3D point as `X, Y, Z` in millimetres. Read the coordinates from the hover probe. The comment then shows as a 3D pin at that location, so reviewers can discuss a specific fillet or endplate edge rather than "somewhere near the tip".

Reviewers approve, request changes or leave a comment. A pull request becomes mergeable when it meets the project's policy: no outstanding change requests, the required number of approvals and, if configured, passing gates on the latest revision. [Workbench & review](/handbook/workbench/) covers the policy settings and notifications.

## 5. Merge and resolve

Merge from the pull request, or locally:

```bash
talos checkout main
talos merge feat/gurney-flap
```

YAML and JSON files merge structurally. When both sides changed the same binary CAD file, the merge stops and lists the conflicts. Choose a side for each conflicted path, then commit:

```bash
talos resolve cad/rear_wing.stl --theirs
talos commit -m "Merge Gurney flap"
```

## Restores are byte-exact

```bash
talos checkout main
talos mesh verify cad/rear_wing.stl
```

Checkout rebuilds each file from its stored layout and checks the result against the content hash, so you get back exactly the bytes you committed. Talos does not canonicalize or rewrite them. `talos mesh verify` repeats that decode and comparison on demand. Checkout refuses to overwrite uncommitted changes unless you pass `--force`.

`talos mesh canonicalize in.stl out.stl` writes a canonical copy of a binary STL with canonical triangle order and rotation, recomputed normals and zeroed attribute bytes. Use it only to produce a new file deliberately. The output has new bytes and therefore a new file identity.

## Related

- [Models and formats](/modelling/models-and-formats/)
- [Geometry & diffs](/handbook/diffs/) and [STL · Mesh cells](/handbook/stl/)
- [Restore & sync](/handbook/restore/)
- [CLI reference](/reference/cli/)
