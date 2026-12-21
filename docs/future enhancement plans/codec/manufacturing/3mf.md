# 3D Manufacturing Format

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/3mf` · **Names to test:** `.3mf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_3mf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate OPC content types and package relationships. Locate the 3D model via the root relationship, not a hardcoded filename.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Build the same 10 mm cube twice at X=0 and X=30. Expect one object, two occurrences and combined width 40 mm.

## Package directory and members

Implement `manufacturing::fmt_3mf::inspect` against the pinned snapshot. Resolve model units, resources, object IDs, components and build items. Validate vertex indices, 3 × 4 transform convention and material references. Handle required extensions explicitly; separate slicer extras from the core build.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `unit`, `objects`, `build_items`, `triangles`, `materials`, `extensions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/3mf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a build item, isolate its component hierarchy and inspect per-face colors and placement. Keep unbuilt resources in a separate list.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `manufacturing::fmt_3mf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Start with `raw-cdc`. Evaluate **P4-13** on packages with one changed model member and unchanged textures. Preserve OPC relationships, names, metadata and all compression bytes. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A cyclic component or unsupported required extension blocks affected geometry. A slicer project with a missing default model remains an archive.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_3mf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
