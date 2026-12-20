---
title: Content store
description: File, chunk and object identity; what lands on disk; and how Talos chooses a codec for a file.
sidebar:
  order: 3
---

Imagine a parts bin where the part number comes from the part itself. Talos hashes each chunk’s uncompressed bytes with BLAKE3. If that address already exists, another layout can reference it. The same data can be shared even when it appears under different filenames.

**File identity** — BLAKE3 of the complete original file. Changing one header byte changes this hash, even if the shape looks identical.

**Chunk identity** — BLAKE3 of one unit before its outer storage compression. For a specialized codec, the unit may already contain transformed data.

**Object identity** — The hash of a deterministic JSON representation. A layout, an artifact, a tree and a snapshot each answer a different question and have separate IDs.

## What actually lands on disk?

```text
.talos/
  config.toml          repository preferences
  index.sqlite         refs, staging, locks, lookups
  store/objects/       content-addressed JSON
  store/chunks/        framed byte payloads
  audit/ledger.sqlite  linked event records
```

The chunk store tries Zstandard level 3. It keeps the compressed form only when it clears a roughly 5% saving threshold. A leading byte says how to read the frame: `00` for plain bytes, `01` for Zstd. The chunk ID stays independent of compression level.

## Which codec gets the file?

A file kind drives display and merge policy. A codec specifies how to recover bytes. Recognizing SolidWorks, CGNS, Fluent, Gmsh, VTK, STAR-CCM+, Blender, glTF or FBX doesn’t imply a specialized encoder.

| Stored layout | Eligible input | Selection |
| --- | --- | --- |
| [raw-cdc](/handbook/raw/) | Any file | Universal path |
| [mesh-cells-v1](/handbook/stl/) | Binary STL | On by default |
| [ugrid-v1](/handbook/ugrid/) | Binary AFLR3 volume mesh | Opt in |
| [polymesh-delta-v1](/handbook/foam/) | Compatible OpenFOAM revision | Opt in with raw base |

For STL and UGRID the normal size window starts above 64 KiB and ends at 2 GiB by default. Adjust `[codec.mesh] max_bytes` to limit memory. The OpenFOAM directory pass has separate eligibility rules. To bypass the specialized encoders use `talos add --encoding raw-cdc PATH`.

<span class="source-note">crates/talos-core/src/cas/{layout,store,objects}.rs</span>
