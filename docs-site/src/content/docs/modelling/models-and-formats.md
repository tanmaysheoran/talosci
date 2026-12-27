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
| STEP / IGES | `adaptive-streams-v1` for STEP when it saves space, otherwise `raw-cdc` | Workbench tessellation and part tree with the `cad` extra; pipeline and CFD input |
| OBJ / PLY | `raw-cdc`, or `adaptive-streams-v1` when enabled | Workbench preview of polygonal meshes |
| OpenFOAM `polyMesh` | `raw-cdc`, or `polymesh-delta-v1` when enabled | Compact storage of successive revisions; Workbench case summary and runs with the `openfoam` plugin |
| AFLR3 UGRID | `raw-cdc`, or `ugrid-v1` when enabled | `talos mesh inspect`, boundary preview |

Talos also recognizes SolidWorks parts, assemblies, blocks and drawings, Blender, FBX, glTF/GLB, CGNS, STAR-CCM+, Fluent (`.cas`, `.cas.h5`, `.msh.h5` and recognized legacy `.msh`), Gmsh and VTK files. They get typed artifacts and explicit conflict resolution on merge. With `codec.adaptive true`, Talos can also unpack or rearrange their data to save space. Recognition alone does not mean Talos parses the CAD content.

## Review a saved engineering scene

Open a committed file in Workbench. **File inspection** shows what the reader recognized at that snapshot. For a viewable file, choose a part in the list or select its surface to see its source properties, and read live triangle, vertex, part and dimension stats in the inspector. **Surface display** switches between the available colors, neutral shading and result channels. A missing value stays blank or reads “no data”. Changing a display mode leaves the committed file alone.

### Work with parts

The parts list can be sorted and filtered, and you can select several parts at once. Use the eye next to a part to hide or show it. Right-click a part, in the list or in the 3D view, to focus it, hide it, hide all others or copy its details. Right-click empty space for camera views and display options. Dragging with the right button still pans.

Parts that were hidden when a file was saved in Blender 2.80 or later start hidden here too. **Show all** brings them back. The first view ignores a part that is far larger than everything else, such as a ground plane. **Fit all** includes it.

Click in a 3D view to use these keys. They work in every viewer, except where noted.

| Key | Action |
| --- | --- |
| `1`, `3`, `7` | Front, right and top view. Hold Ctrl for back, left and bottom. |
| `R` | Isometric view |
| `Home`, `F` | Fit all, focus the selection |
| `Z` | Wireframe |
| `H`, Shift+`H`, Alt+`H` | Hide the selection, hide all others, show all (scenes with a parts list) |
| `G`, `L` | Grid and legality display (STL, STEP and comparison views) |

| Input | What the view uses |
| --- | --- |
| Binary STL, STEP, Part 21 (`.p21`) and IGES | [Progressive detail](/handbook/stl/#inspect-a-large-model) and supported face colors. STEP, `.p21` and IGES require `cad` on the server. |
| GLB | Static glTF 2 geometry, material factors and embedded textures in the supported subset. External resources, animation, skins and morph targets are unavailable. |
| FreeCAD (`.FCStd`) | Cached BRep triangulations, BMS meshes, placements, styles and fallback primitives (Z-up). When no surface is available, `cad` can tessellate supported analytic BReps. The server must support process CPU and address-space limits. |
| SOLIDWORKS (`.sldprt`, `.sldasm`, `.slddrw`) | Saved part and assembly tessellations or supported Parasolid XT partitions (Y-up). When the assembly lacks usable display data, Workbench can load referenced `.sldprt` files from the same snapshot with identity placement. A 2D drawing can show its embedded image. |
| Maya ASCII (`.ma`) and binary (`.mb`) | Saved polygon meshes, supported transforms, primitives and shader assignments (Y-up). Both `FOR4` and `FOR8` binary containers are supported. For rigged models, save the evaluated mesh or link a GLB. Workbench does not evaluate skinning or run scripts. |
| Blender (`.blend`, `.blend1`, …) | Saved mesh instances, transforms, `CustomData` attributes, and diffuse or Principled BSDF colors across 2.48–5.x, including Zstd-compressed files (Z-up). Files without saved world matrices use the location, XYZ Euler rotation and scale of each object and its parents. An object that needs a constraint or another unsupported placement is left out, and a warning names it. |
| Fusion (`.f3d`, `.f3z`) | Saved OGS display meshes with supported body colors (Z-up), or supported ShapeManager SAB BRep and embedded mesh blobs (Y-up), including Zstd ZIP archives. Fusion history and joints are not evaluated. Packaged designs can appear in their individual saved coordinates. |
| Ansys Mechanical APDL (`.cdb`) | Exterior triangles for 19 solid, shell and plane element families (including degenerate prisms, pyramids and tets, Z-up). Archives over 2,000 elements group objects by material and type. |
| Ansys Fluent CFF | Supported `.cas.h5` or `.msh.h5` geometry and explicitly paired `.dat.h5` results. Install `fluent` on the server. |

Check the warnings below the viewer before using the dimensions. For example, a Maya scene can show a saved mesh while skipping another shape that needs skinning or contains polygon holes. The part count and dimensions describe the displayed geometry.

**Embedded image** means the viewer found a saved picture in a Fusion or SOLIDWORKS file. Only interactive surfaces offer orbit, wireframe and part selection. If the file has no usable 3D cache, save it again with display data or link a GLB export.

Any native design format can still use an explicit `.talos-preview.json` static GLB export committed beside the source. The companion link pins both files by content hash and takes precedence when present.

### Link an export or result

Use `talos inspect PATH --json` on both committed files. Copy each `content_hash` into the corresponding field below. Paths are relative to the repository root. Store the descriptor beside the source with the indicated suffix, then commit it. The viewer checks both hashes at the same revision. A matching link records the relationship you chose; check the export against your design before sharing it.

For `parts/shaft.SLDPRT`, create `parts/shaft.SLDPRT.talos-preview.json`:

```json
{
  "schema": "talos.preview-link.v1",
  "source_hash": "<shaft content_hash>",
  "glb_path": "exports/shaft.glb",
  "glb_hash": "<GLB content_hash>"
}
```

For `flow/room.dat.h5`, create `flow/room.dat.h5.talos-case.json`:

```json
{
  "schema": "talos.case-link.v1",
  "source_hash": "<data content_hash>",
  "case_path": "flow/room.cas.h5",
  "case_hash": "<case content_hash>"
}
```

Choose the mesh used for the solve. The reader checks available mesh identifiers and entity ranges. Some files omit a mesh fingerprint, so two similarly sized meshes can be indistinguishable from the result records alone.

For supported Fluent results, select a frame and channel to see temperature (K), static pressure (Pa) or velocity components (m/s). **Velocity U**, **Velocity V** and **Velocity W** use the solver’s stored components. Only available channels appear. For example, a planar result may have U and V alone. Select a surface to read its signed value in the legend.

A 2D case displays cell interiors. On 3D boundaries, a face value and the adjacent owner's cell value are distinct channels. The reader lists supported phases and scalars within a limit of 16 fields, 600,000 samples and 16 MiB per scene. It prioritizes coverage across frames and associations. A warning identifies omitted channels. The reader checks all supported channels, including those left out of the preview. Invalid sections or more than 96 MiB of selected dataset reads in a file stop the preview. Fields on a moving mesh with changing topology need separate exports.

Scene readers limit input size and decoded geometry. Native triangle scenes are limited to 200,000 triangles, 600,000 vertices and 16 MiB of JSON. A companion GLB can be up to 32 MiB. If a file has only metadata, download the original or use a smaller supported export.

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

`mesh inspect` accepts a workspace path or a content hash. For `mesh-cells-v1` it reports triangle and cell counts and stream sizes. For `ugrid-v1` it reports byte order, precision, surface counts and tetrahedron, pyramid, prism and hexahedron counts. For `polymesh-delta-v1` it reports the patch size.

When an STL falls back to `raw-cdc`, `too_large` means the input exceeded `codec.mesh.max_bytes`. `candidate_limit` means the adaptive planner reached its temporary memory or chunk limit while evaluating the mesh. Other reasons include `not_binary_stl`, `too_small`, `zero_triangles`, `codec_disabled`, `roundtrip_mismatch` and `no_size_gain`.

To compare `mesh-cells-v1` with `raw-cdc` on your own file, run `talos mesh bench cad/rear_wing.stl`.

## Turn codecs on or off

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

**`adaptive-streams-v1`** is on by default for STEP. To use it for every file, including archives, SolidWorks, FBX, Blender, VTK and solver files, turn it on before you add them:

```bash
talos config codec.adaptive true
```

Large archives can take several times longer to restore. Check [what it saves and costs](/handbook/raw/#what-it-saves) for your file type first.

`talos add --encoding raw-cdc <paths>` bypasses every codec for one command. Collaborators need clients that support `ugrid-v1`, `polymesh-delta-v1` or `adaptive-streams-v1` to restore or sync those layouts. The [STL](/handbook/stl/), [UGRID](/handbook/ugrid/), [polyMesh](/handbook/foam/) and [adaptive storage](/handbook/raw/#let-file-structure-guide-the-cuts) handbook pages describe each format.

## GPU for storage work

CUDA supports UGRID and OpenFOAM. Vulkan supports UGRID. Both can rank binary STL vertices with optional plugins. GPU use is off by default and falls back to the CPU. It never changes what is stored, and it does not affect the CFD solver ([why](/modelling/distributed-compute/#storage-gpu-versus-solver-compute)).

```bash
talos config --global compute.gpu true   # default for this user on this machine
talos config compute.backend vulkan      # or cuda (default)
talos gpu                                # inspect settings and plugin paths
```

`add`, `checkout`, `hydrate` and `mesh verify` accept `--gpu` or `--no-gpu` for one command. See [CPU, CUDA and Vulkan](/handbook/compute/).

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
