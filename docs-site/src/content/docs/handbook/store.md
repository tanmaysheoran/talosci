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

## When is a write saved?

A command that reports success has done more than write a file. Before a layout, snapshot, branch or tag starts to depend on new bytes, Talos:

1. writes them to a temporary file in the same directory and syncs that file
2. gives the file its final name
3. syncs the directory that holds the name, and every parent directory up to the store

When Talos adopts existing content, it verifies the stored bytes, syncs the file and repeats the directory syncs. An earlier write may have stopped with the file visible but its name still at risk. Dependent database transactions and branch updates come last. If a command stops before it replies, recovery can select the previous state or the complete new state. Check the branch before retrying. Unused objects can remain for `talos gc` to collect later.

This covers new writes and content that a newer Talos version has reused. It doesn’t apply to data written by an older version and never touched since. The guarantee needs storage that honors sync requests. A drive or network mount that reports a sync it did not perform can still lose data, so keep backups. S3-compatible and other hosted services keep their own durability rules.

Talos never skips a failed sync. If the filesystem can’t sync a directory, the command stops and names the path. See [If a storage write fails](/handbook/restore/#if-a-storage-write-fails).

## Which codec gets the file?

A file kind drives display and merge policy. A codec specifies how to recover bytes. SolidWorks, CGNS, Fluent, Gmsh, VTK, STAR-CCM+, Blender, glTF and FBX have no encoder of their own. Adaptive storage looks at what a file contains, so it can cover all of them.

| Stored layout | Eligible input | Selection |
| --- | --- | --- |
| [raw-cdc](/handbook/raw/) | Any file | Universal path |
| [mesh-cells-v1](/handbook/stl/) | Binary STL | On by default |
| [ugrid-v1](/handbook/ugrid/) | Binary AFLR3 volume mesh | Opt in |
| [polymesh-delta-v1](/handbook/foam/) | Compatible OpenFOAM revision | Opt in with raw base |
| [adaptive-streams-v1](/handbook/raw/#let-file-structure-guide-the-cuts) | Any file over 64 KiB | On by default for STEP, opt in for the rest |

For STL and UGRID the normal size window starts above 64 KiB and ends at 2 GiB by default. Adjust `[codec.mesh] max_bytes` to limit memory. The OpenFOAM directory pass has separate eligibility rules. To bypass the specialized encoders use `talos add --encoding raw-cdc PATH`.

<span class="source-note">crates/talos-core/src/cas/{layout,store,objects,durability,immutable}.rs</span>
