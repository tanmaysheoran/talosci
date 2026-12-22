---
title: Models and formats
description: How TalosCI stores, inspects and previews the STL, STEP/IGES, OBJ/PLY, OpenFOAM polyMesh and AFLR3 UGRID files that CAD and CFD engineers work with.
sidebar:
  order: 2
---

Talos commits files, not interpretations of them. Every committed file has an identity derived from its exact bytes, and `talos checkout` gives those bytes back. A codec changes only how the bytes are stored. Tessellations and previews are generated alongside for viewing and analysis; they never replace what you committed.

## What happens to each format

| Format | Stored as | What you can do with it |
| --- | --- | --- |
| Binary STL | `mesh-cells-v1` when eligible (on by default), otherwise `raw-cdc` | Geometry diffs, deviation heatmaps, watertightness, volume and frontal area, Workbench 3D view |
| ASCII STL | `raw-cdc` (the mesh codec needs binary STL) | Workbench can convert it to binary as a new commit |
| STEP / IGES | `raw-cdc` | Workbench tessellation and part tree with the `cad` extra; pipeline and CFD input |
| OBJ / PLY | `raw-cdc` | Workbench preview of polygonal meshes |
| OpenFOAM `polyMesh` | `raw-cdc`, or `polymesh-delta-v1` when enabled | Compact storage of successive revisions; Workbench case summary and runs with the `openfoam` plugin |
| AFLR3 UGRID | `raw-cdc`, or `ugrid-v1` when enabled | `talos mesh inspect`, boundary preview |

Talos also recognizes SolidWorks parts, assemblies, blocks and drawings, Blender, FBX, glTF/GLB, CGNS, STAR-CCM+, Fluent (`.cas`, `.cas.h5`, `.msh.h5` and recognized legacy `.msh`), Gmsh and VTK files. They get typed artifacts and explicit conflict resolution on merge. Recognition alone does not mean Talos parses the CAD content.

## Lossless storage versus display tessellation

A STEP or IGES file is a boundary representation, so the Workbench must tessellate it before it can draw it. With the `cad` extra, OpenCASCADE tessellates at `draft`, `standard` or `fine` quality. Each quality is tessellated once per file content and cached under `.talos/workbench/cad-cache/`. The cache can be regenerated at any time and is never part of a snapshot. The committed STEP file is unchanged.

If you need the tessellation as a tracked file, for example as CFD input, the Workbench model page can export a companion binary STL from the STEP file as a new commit. Pipelines can also tessellate STEP directly; see [CFD workflow](/modelling/cfd-workflow/).

Mesh previews follow the same rule. `talos mesh preview` decimates an STL, or extracts the boundary of a UGRID volume mesh, for display. The full mesh stays exactly as committed.

## Inspect and verify stored meshes

```bash
talos add cad/rear_wing.stl          # prints the encoding and any fallback reason
talos mesh inspect cad/rear_wing.stl
talos mesh verify cad/rear_wing.stl  # decode and compare with the stored content hash
talos mesh preview cad/rear_wing.stl --max-triangles 50000 --out preview.json
```

`mesh inspect` accepts a workspace path or a content hash. For `mesh-cells-v1` it reports triangle and cell counts and stream sizes. For `ugrid-v1` it reports byte order, precision, surface counts and tetrahedron, pyramid, prism and hexahedron counts. For `polymesh-delta-v1` it reports the patch size. When an STL falls back to `raw-cdc`, the reason is one of `not_binary_stl`, `too_small`, `too_large`, `zero_triangles`, `codec_disabled`, `roundtrip_mismatch` or `no_size_gain`.

To compare `mesh-cells-v1` with `raw-cdc` on your own file, run `talos mesh bench cad/rear_wing.stl`.

## Enable the mesh codecs

Codec settings are per repository and live in `.talos/config.toml`.

**`mesh-cells-v1` (binary STL)** is on by default. `[codec.mesh]` controls it. `enabled = false` stores every STL raw, and `max_bytes` (default 2 GiB) caps the file size the codec will process. Both settings also apply to UGRID.

```toml
[codec.mesh]
max_bytes = 134217728   # 128 MiB; larger files are stored raw
```

**`ugrid-v1` (AFLR3)** must be enabled **before** you add the mesh. It supports `.b8.ugrid`, `.lb8.ugrid`, `.b4.ugrid`, `.lb4.ugrid` and unambiguous `.ugrid` files with 32-bit labels.

```bash
talos config codec.ugrid true
talos add case/grid.b8.ugrid
talos mesh inspect case/grid.b8.ugrid
talos mesh preview case/grid.b8.ugrid --out boundary.json
```

**`polymesh-delta-v1` (OpenFOAM)** stores a new mesh as exact corrections against the version in `HEAD`:

```bash
talos config codec.polymesh_delta true
talos add case/constant/polyMesh     # stage points, faces, owner, neighbour and boundary together
```

The version in `HEAD` at the same paths must itself be stored as `raw-cdc`, so a delta is never built on another delta and a restore never follows a chain. The first revision of a case is therefore stored raw. The parser expects binary `points`, `faces`, `owner` and `neighbour` files with little-endian 32-bit labels and 64-bit scalars. Talos keeps a delta only when it verifies byte for byte and saves storage. Otherwise, it falls back to `raw-cdc`.

`talos add --encoding raw-cdc <paths>` bypasses every codec for one command. Collaborators need clients that support `ugrid-v1` or `polymesh-delta-v1` to restore or sync those layouts. The [STL](/handbook/stl/), [UGRID](/handbook/ugrid/) and [polyMesh](/handbook/foam/) handbook pages describe each format.

## GPU for storage work

On Linux with an NVIDIA GPU, driver and CUDA Toolkit, the UGRID and OpenFOAM codecs can use CUDA. GPU use is off by default and falls back to the CPU. It never changes what is stored, and it does not affect the CFD solver ([why](/modelling/distributed-compute/#storage-gpu-versus-solver-compute)).

```bash
talos config --global compute.gpu true   # default for this user on this machine
talos gpu                                # preference, enabled codecs, nvcc, cached backend
```

`add`, `checkout`, `hydrate` and `mesh verify` accept `--gpu` or `--no-gpu` for one command. See [CPU & CUDA](/handbook/compute/).

## Units, axes and geometry checks

Talos stores coordinates as they are. Its geometry metrics follow these conventions:

- **Millimetres.** STL coordinates are treated as millimetres. Bounding boxes and deviations are reported in mm, surface area in mm², volume in cm³ and frontal area in m².
- **X is streamwise.** Frontal area is the projection onto the YZ plane. The CFD case applies flow along +X and measures lift along +Z, so a negative lift coefficient means downforce.
- **Watertight** means every edge is shared by exactly two oppositely oriented triangles, with no degenerate triangles or non-finite vertices. Treat the reported volume as meaningful only for a watertight mesh.
- **STEP tessellation** is returned in millimetres and keeps the CAD Z-up orientation.

The Workbench model analysis warns when a model's bounding box is 10 units or smaller (probably metres) and when a model is not watertight. With the motorsport plugin, it also checks the regulation envelope and warns when the geometry fits only after scaling from inches. A model with no triangles or non-finite coordinates cannot be sent to CFD.

:::caution[Scaling changes the committed file]
The Workbench upload dialog can scale an STL from m, cm or in to mm and convert ASCII to binary. The model page can do the same for a committed STL as a new commit. In both cases, Talos stores the converted bytes, not your original export. Keep the original file in the repository if you need it.
:::

For large meshes on machines with little memory, `RAYON_NUM_THREADS=4` limits Talos to four CPU workers. Commands such as `talos add --lazy` and `talos clone --lazy` defer large files until `talos hydrate` fetches them; see [Restore & sync](/handbook/restore/).

## Related

- [Geometry review](/modelling/geometry-review/)
- [Content store](/handbook/store/) and [Geometry & diffs](/handbook/diffs/)
- [CLI reference](/reference/cli/)
