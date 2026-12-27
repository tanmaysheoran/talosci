---
title: Extending storage
description: How to add or change a storage codec, layout, GPU path or geometry diff in talos-core without breaking stored data.
sidebar:
  order: 4
---

Storage changes are the riskiest changes in TalosCI, because data written today must restore byte for byte years from now. This page explains where the code lives and the rules a change must follow. The handbook covers how each existing codec works: [raw-cdc](/handbook/raw/), [STL](/handbook/stl/), [UGRID](/handbook/ugrid/) and [OpenFOAM](/handbook/foam/).

## The model you are extending

Every committed file has two separate records:

- An **artifact** (`objects/mod.rs`) records identity: kind, media type, size, `content_hash` (BLAKE3 of the original bytes) and optional semantic metadata. Artifact IDs, trees, snapshots and derivation keys depend only on this record.
- A **layout** (`cas/layout.rs`) records how the bytes for one `content_hash` are stored. A layout is a JSON object with an `encoding` tag and a list of chunk references.

Because of this split, a file can be re-encoded without changing history. Keep it that way: an encoder must never change anything that feeds `artifact_id`.

## Where things live

| Concern | Location |
| --- | --- |
| Encoding names (`raw-cdc`, `mesh-cells-v1`, `ugrid-v1`, `polymesh-delta-v1`, `adaptive-streams-v1`) | `ENCODING_*` constants and the `LayoutBody` enum in `cas/layout.rs` |
| Metadata validation before trusting a layout | `Layout::validate` in `cas/layout.rs` |
| Chunks reachable from a layout (GC and sync) | `Layout::referenced_chunks` in `cas/layout.rs` |
| Per-file storage selection and raw fallback | `CodecPolicy::encode` in `repo/storage/planner.rs`, `mesh::encode_file` in `mesh/encode.rs` and `FallbackReason` in `mesh/mod.rs` |
| Decoding to memory and to a workspace file | `mesh::decode_layout` and `decode_layout_to_file_with_cache` in `mesh/mod.rs` |
| `talos mesh inspect` output | `mesh::inspect_layout` in `mesh/mod.rs` |
| STL codec | `mesh/` (`canon.rs`, `segment.rs`, `cell.rs`, `normals.rs`, `aux.rs`, `ord.rs`, `head.rs`) |
| UGRID codec | `mesh/ugrid.rs`, with an optional GPU plugin in `mesh/ugrid/cuda.rs` |
| OpenFOAM polyMesh delta | `polymesh/` (matching, topology, points, views, validation, composition), `cas/polymesh_delta.rs` (decoder), `repo/polymesh_delta/` (consecutive anchor selection and directory prepass during `add`) |
| Separated streams | `streams/` (compressed streams, STEP references, Base64, byte planes and rebuilding), `cas/streams.rs` (layout) and `repo/storage/planner/streams.rs` (pricing) |
| File classification | `ArtifactKind::classify` in `objects/mod.rs` |
| Codec settings and `talos config` keys | `repo/config/codec.rs` and `repo/config.rs` |
| Ingest entry points | `TalosRepo::add` in `repo/workspace/staging.rs` and `TalosRepo::ingest_bytes_with_policy` in `repo/storage/ingest.rs` |

All paths are relative to `crates/talos-core/src/`.

The repository reuses a compatible stored layout before pricing a new one. For the files that `codec.adaptive` covers, `CodecPolicy::encode` compares an eligible binary STL, structured byte ranges or separated streams against ordinary chunking. When ordinary chunking is cheaper, it calls `mesh::encode_file`. `ugrid-v1` requires a UGRID path and `[codec] ugrid = true`. STL encoding requires the STL extension or kind. Other single files use `raw-cdc`.

polyMesh deltas need several files and a base in `HEAD`, so `TalosRepo::add` prepares those layouts before normal per-file ingest.

## Supporting another format

Most formats don't need a codec of their own. `adaptive-streams-v1` already unpacks DEFLATE streams, decodes Base64 and rearranges number arrays in any file. Add a `StructureAdapter` in `repo/storage/planner.rs` when a format has boundaries that the general search can't find. An adapter recognizes the format from its first bytes and returns validated ranges. It never changes how the file is restored. Leave `qualified` off until the format passes the [family benchmark](https://github.com/tanmaysheoran/talosci/blob/main/research/benchmarks/adaptive_history/README.md).

To add a transform, define a new segment in `streams/recipe.rs` and describe it in the [format specification](https://github.com/tanmaysheoran/talosci/blob/main/docs/spec/adaptive-streams-v1.md). Rebuild and compare every segment before you store it.

## Adding a codec

1. **Name it with a version.** Use a new name such as `<format>-v1`. Add an `ENCODING_*` constant and a `LayoutBody` variant with `#[serde(rename = "...")]`. Use `#[serde(deny_unknown_fields)]` on metadata structs, as the UGRID and polyMesh structs do.
2. **Write the encoder as a pure transform.** Codecs only transform bytes. The chunk store compresses with Zstd and hashes the bytes before compression, so the Zstd level or library version never affects chunk identity.
3. **Check the round trip before choosing the layout.** Decode the candidate in memory and compare it with the input. If it differs, if the input is unsupported, or if the layout would not save storage, return a fallback reason and store `raw-cdc`.
4. **Make it opt in.** Add a field to `CodecSection` with `#[serde(default)]`, add the `talos config` key, and check the flag in `encode_file` or the `add` prepass. New codecs default to off.
5. **Decode defensively.** Add match arms in `decode_layout`, `decode_layout_to_file_with_cache` and `inspect_layout`. Validate counts and sizes in `Layout::validate` before allocating. Verify the size and `content_hash` of the output, and never replace a destination file with unverified bytes.
6. **Report every chunk.** Extend `referenced_chunks`. A chunk missing from this list will be deleted by `talos gc` and skipped by `talos push`.
7. **Expose it if needed.** If Python needs a new option, add it to `NativeRepo` in `crates/talos-py` and to `TalosRepository` (see [Architecture](/development/architecture/#from-the-cli-to-rust)). `talos add --encoding` accepts a fixed list of names in `cli/main.py`. Update that list only if users should be able to request the codec directly.

### Fallback is expected

`FallbackReason` explains why the encoder chose `raw-cdc`. For example, `too_large` means the source exceeded the configured size limit. `candidate_limit` means the adaptive planner ran out of room to hold a trial encoding. Other reasons include `not_binary_stl`, `not_ugrid`, `too_small`, `roundtrip_mismatch`, `no_size_gain`, `codec_disabled` and `encoder_error`.

`talos add` and `talos mesh inspect` display the reason from the index. Give each new variant a stable snake_case string. A codec can decline an input and fall back to raw storage. Propagate errors from writing, syncing or verifying persisted data.

## Making a write durable

A record must never name content that a power loss could remove. `cas/durability.rs` and `cas/immutable.rs` own the filesystem steps, and `repo/storage/confirm.rs` applies them to a whole snapshot. When you add a storage path:

- **Use the store methods.** Write chunks through `ChunkSink::put` and JSON through `ObjectStore`. They sync the file, install it without replacing a valid one and sync each directory up to the store root. A success from these methods means the key is durable.
- **Confirm before you skip.** `exists` only shows that a name is visible. If your code reuses a key instead of writing it, confirm the key before a database row or reference depends on it.
- **Publish in order.** Chunks and base streams come first, then the layout, the database row, and last the reference. Keep one confirmation scope for one operation and don’t cache it for the next.
- **Let storage errors through.** `encode_file` and the polyMesh prepass fall back to `raw-cdc` only for codec errors. Check `TalosError::storage_failure` before you treat an error as a fallback or as “another writer won”.
- **Keep reads pure.** Reads, `fsck`, diffs and size estimates must not create directories or sync anything.
- **Replace mutable files with `replace_owned_file`.** It takes the directory that already exists as a boundary and syncs everything below it.

A remote adapter implements `RemoteBackend`. If its `exists` can report a file that is not yet durable, override `confirm_for_publication`. Push calls it for each reused key before the reference changes. The default accepts the service’s own storage contract.

In Python, a failure is a `talos_ci.StorageDurabilityError`, a subclass of `RuntimeError`. Re-raise it before any handler that turns a `RuntimeError` into a conflict, a “not found” answer or a retry. Its `phase`, `path`, `os_code`, `installed` and `recorded` attributes describe what happened. Add a test that fails each step of the new path; see [Testing durability](/development/testing-and-release/#testing-durability).

## Compatibility rules

- **A frozen format never changes.** After a format is frozen, any change to canonical rules, constants or blob formats needs a new encoding name, such as `mesh-cells-v2`. Decoders for old versions stay in the codebase.
- **Readers need support.** A client without the decoder cannot restore or sync a layout. The README states this for `ugrid-v1` and `polymesh-delta-v1`. This is the main reason new codecs are opt in.
- **Avoid decode chains.** `polymesh-delta-v1` embeds its raw bases as chunk references, so restoring a delta never follows another delta. Keep restore cost bounded the same way.
- **Results are deterministic.** For the same input and settings, layout and chunk hashes must be the same on every platform and with any number of threads. `mesh_golden.rs` runs on x86-64 Linux, ARM64 Linux and macOS in CI.
- **A CPU decoder is required.** Every persisted format must be decodable on a CPU-only host.

`research/ROADMAP.md` ("What every change must preserve") lists the full acceptance criteria. They include byte-exact comparison through end of file, corruption and interruption tests, checkout after GC, lazy clone and hydration.

## GPU paths

GPU support is an accelerator for an existing CPU codec. It is never a separate format.

- `cuda.rs` embeds the `.cu` sources from `crates/talos-core/cuda/` and compiles them with `nvcc` (including `--fmad=false`) into a cache under the Talos config directory. It loads the cached library when the compute preference is on. `TALOS_UGRID_CUDA` and `TALOS_POLYMESH_CUDA` can name a library path explicitly.
- `compute.backend` selects CUDA or Vulkan before any plugin lookup. `gpu.rs` loads trusted absolute paths. Vulkan UGRID lives in `crates/talos-vulkan/`; the CUDA and Vulkan STL rankers are built separately from `research/benchmarks/gpu_grouping/`. The base VCS has no wgpu dependency.
- Each plugin (`mesh/ranked.rs`, `mesh/ugrid/cuda.rs`, `polymesh/cuda.rs`, `polymesh/points/cuda.rs`) loads a C entry point with `libloading`. It must produce exactly the CPU bytes. If a block fails or is rejected, that block runs on the CPU, so the GPU path affects speed and never results.
- `TALOS_UGRID_CUDA_TRACE=1` and `TALOS_POLYMESH_CUDA_TRACE=1` print one stderr line per GPU call or fallback.

Add a GPU path only after the CPU codec is correct and measured, and only for stages where profiling shows the GPU wins including transfers. The [compute chapter](/handbook/compute/) and `research/README.md` describe how the CUDA and Vulkan work was measured.

## Geometry diffs

Diffs read layouts and never change them. The [geometry and diffs chapter](/handbook/diffs/) explains the method. The code lives here:

- `mesh/diff.rs` (`diff_mesh_layouts`) compares `mesh-cells-v1` layouts cell by cell, so a local edit only decodes the changed cells.
- `geom/mod.rs` (`diff_stl_layouts`) computes sampled symmetric Hausdorff deviation with a cell bounding-volume hierarchy for heatmaps.
- `diff/mod.rs` handles structured YAML and JSON diffs and three-way merges.
- `python/talos_ci/report/analysis.py` (`build_enriched_diff`) combines these results for the CLI, Workbench and MCP.

A diff for a new format should work from any layout of that format, including `raw-cdc`. Use codec structure only to make it faster.

## Documenting a format

Frozen formats get a specification in `docs/spec/`, modeled on `docs/spec/mesh-cells-v1.md`: guarantees, canonical rules, constants, binary stream layouts and measured results. Add or update the matching handbook chapter, and record the opt-in key in the [configuration reference](/reference/configuration/).

## Related

- [Handbook: store](/handbook/store/)
- [Handbook: restore](/handbook/restore/)
- [Testing and release](/development/testing-and-release/#testing-storage-and-codec-changes)
- [Handbook reference](/handbook/reference/)
