---
title: Formats and codecs
description: What TalosCI stores losslessly, which files are recognized or previewed, and how to choose a codec.
sidebar:
  order: 5
---

Talos keeps every original file byte-for-byte. A **codec** changes how those bytes are stored and reconstructed; it does not change what the working tree contains. **Recognition** and **preview** are separate from lossless storage support.

## Lossless storage layouts

| Layout | Input | Enabled by | Notes |
| --- | --- | --- | --- |
| `raw-cdc` | Any file | Always | Universal fallback; content-defined chunking plus Zstandard framing |
| `mesh-cells-v1` | Binary STL | On by default | Order- and rotation-invariant canonical triangles; store/restore exact bytes |
| `ugrid-v1` | Binary AFLR3 volume mesh (`.b8`, `.lb8`, `.b4`, `.lb4`, unambiguous `.ugrid`) | `codec.ugrid true` | Requires no previous revision; unsupported inputs use raw |
| `polymesh-delta-v1` | Compatible OpenFOAM `polyMesh` revision | `codec.polymesh_delta true` with a coherent raw anchor in `HEAD` or embedded in a flat v1 delta | Stores flat consecutive deltas anchored to verified raw streams; never chains deltas |
| `adaptive-streams-v1` | STEP by default, any file over 64 KiB with `codec.adaptive true` | `codec.adaptive` | Unpacks compressed data, decodes Base64, separates STEP references and rearranges number arrays |

The normal mesh size window is above 64 KiB and up to 2 GiB by default. `codec.mesh.max_bytes` lowers that ceiling. A specialized encoder falls back to `raw-cdc` when a file is ineligible, fails verification, or would not save storage.

## Switching codecs

```bash
# Binary STL and STEP are enabled by default. The rest are opt-in.
talos config codec.adaptive true
talos config codec.ugrid true
talos config codec.polymesh_delta true
```

`codec.adaptive` takes three values:

- `auto`, the default, covers STEP files.
- `true` covers every file. Unpacked archives can take several times longer to add and restore.
- `false` covers none.

Talos compares the exact cost of new chunks and layouts before it writes a file, and keeps ordinary chunks when they are cheaper. Learn [how it works and what it saves](/handbook/raw/#let-file-structure-guide-the-cuts).

For OpenFOAM, commit a raw baseline before adding a delta-encoded revision:

```bash
talos add --encoding raw-cdc case/constant/polyMesh
talos commit -m "Store baseline mesh"
# Replace the mesh files at the same paths, then:
talos add case/constant/polyMesh
talos commit -m "Revised mesh"
```

Clients that read or restore a repository need support for every layout it references. A client that does not understand `ugrid-v1`, `polymesh-delta-v1` or `adaptive-streams-v1` cannot restore those artifacts even though it may read the rest of the repository.

## Inspect a revision

```bash
talos inspect assembly.step
talos inspect results/room.dat.h5 --rev main --json
```

`talos inspect` reads a committed file. The `talos.inspection.v1` report includes the resolved snapshot, format evidence, units when known, references and warnings. A **candidate** needs more evidence. A **partial** report can identify the format while omitting unsupported records. A missing local object, a link or an input over the 256 MiB inspection limit can leave only name hints. The command never opens a vendor application or follows a dependency outside the snapshot.

Built-in readers cover binary and ASCII STL, STEP Part 21, Gmsh, FreeCAD, Fusion design archives, Blender, Maya ASCII and binary, Ansys Workbench projects and supported legacy or HDF5 Fluent layouts. SOLIDWORKS part, assembly and drawing reports describe container evidence; the file suffix supplies the proposed document role. `talos mesh inspect` reports storage details separately.

## Recognized and previewed formats

See [engineering scenes](/modelling/models-and-formats/#review-a-saved-engineering-scene) for textures, simulation fields, supported native geometry and the export and case link formats.

The Workbench renders native in-UI 3D scenes for FreeCAD (`.FCStd`), SOLIDWORKS (`.sldprt`, `.sldasm`, `.slddrw`), Maya ASCII and binary (`.ma`, `.mb`), Autodesk Fusion (`.f3d`, `.f3z` including Zstd ZIP), Blender 2.48–5.x (`.blend`, `.blend1`, …), Ansys Mechanical APDL (`.cdb`), and STEP Part 21 (`.p21`, with `cad`), and can tessellate STEP and IGES files with OpenCASCADE or preview OBJ and PLY files. The [saved scene guide](/modelling/models-and-formats/#review-a-saved-engineering-scene) explains which geometry each reader uses. Install `cad` for supported FreeCAD BReps without cached triangulations. Fusion and SOLIDWORKS files with only a readable thumbnail show **Embedded image**. Explicit `.talos-preview.json` GLB companions remain supported as overrides. All previews are display surfaces; original files stay unchanged in the store.

The VCS also recognizes SolidWorks parts, assemblies, blocks and drawings, IGES, Blender, FBX, glTF/GLB, CGNS, STAR-CCM+, Fluent (`.cas`, `.cas.h5`, `.msh.h5` and recognized legacy `.msh`), Gmsh and VTK XML families. They receive typed artifacts and explicit conflict resolution.

:::caution
An artifact can have a recognized type even when no reader can display it. Talos can store and restore the original bytes in either case.
:::

## Compatibility checklist

- Keep `.talos/config.toml` with the repository; codec switches are repository settings, not machine settings.
- Enable `codec.ugrid` or `codec.polymesh_delta` before staging the files that should use them.
- To force a raw layout for one path, use `talos add --encoding raw-cdc <path>`.
- Check a stored artifact with `talos mesh inspect <path>` and confirm recovery with `talos mesh verify <path>`.

For algorithm details, see [Raw files](/handbook/raw/), [STL · Mesh cells](/handbook/stl/), [AFLR3 · UGRID](/handbook/ugrid/) and [OpenFOAM · polyMesh](/handbook/foam/).
