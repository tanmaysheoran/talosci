# Fusion distributed design

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/fusion-archive` · **Names to test:** `.f3z`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_fusion_archive.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check package framing and a Fusion distributed design manifest or export inventory.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A root referencing one design twice has two edges and one child definition.

### Reuse and related fixtures

- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.
- [Autodesk Fusion design](../native/fusion-design.md): Inspect embedded design members through the same F3D adapter.

## Package directory and members

Implement `native::fmt_fusion_archive::inspect` against the pinned snapshot. Map packaged designs by document identity and revision. Resolve occurrence links to package members before using the F3D reader.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `root_design`, `designs`, `revisions`, `links` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/fusion-archive/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand the dependency tree and isolate a packaged component.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `native::fmt_fusion_archive::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Two possible roots require explicit selection.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/native/test_fmt_fusion_archive.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
