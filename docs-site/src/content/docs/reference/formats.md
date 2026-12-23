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

The normal mesh size window is above 64 KiB and up to 2 GiB by default. `codec.mesh.max_bytes` lowers that ceiling. A specialized encoder falls back to `raw-cdc` when a file is ineligible, fails verification, or would not save storage.

## Switching codecs

```bash
# STL is enabled by default; UGRID and OpenFOAM deltas are opt-in.
talos config codec.ugrid true
talos config codec.polymesh_delta true
```

For OpenFOAM, commit a raw baseline before adding a delta-encoded revision:

```bash
talos add --encoding raw-cdc case/constant/polyMesh
talos commit -m "Store baseline mesh"
# Replace the mesh files at the same paths, then:
talos add case/constant/polyMesh
talos commit -m "Revised mesh"
```

Clients that read or restore a repository need support for every layout it references. A client that does not understand `ugrid-v1` or `polymesh-delta-v1` cannot restore those artifacts even though it may read the rest of the repository.

## Recognized and previewed formats

The Workbench can tessellate STEP and IGES files for inspection with OpenCASCADE, show assembly parts, and preview polygonal OBJ and PLY files. Tessellation and previews are display surfaces; the original CAD file stays unchanged in the store.

The VCS also recognizes SolidWorks parts, assemblies, blocks and drawings, IGES, Blender, FBX, glTF/GLB, CGNS, STAR-CCM+, Fluent (`.cas`, `.cas.h5`, `.msh.h5` and recognized legacy `.msh`), Gmsh and VTK XML families. They receive typed artifacts and explicit conflict resolution.

:::caution
Recognition alone does not mean Talos has a native parser or specialized codec for that format. Unsupported files are preserved losslessly through raw storage, not decoded and rebuild from their vendor model.
:::

## Compatibility checklist

- Keep `.talos/config.toml` with the repository; codec switches are repository settings, not machine settings.
- Enable `codec.ugrid` or `codec.polymesh_delta` before staging the files that should use them.
- To force a raw layout for one path, use `talos add --encoding raw-cdc <path>`.
- Check a stored artifact with `talos mesh inspect <path>` and confirm recovery with `talos mesh verify <path>`.

For algorithm details, see [Raw files](/handbook/raw/), [STL · Mesh cells](/handbook/stl/), [AFLR3 · UGRID](/handbook/ugrid/) and [OpenFOAM · polyMesh](/handbook/foam/).
