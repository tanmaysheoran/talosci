# USD package

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/usdz` · **Names to test:** `.usdz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_usdz.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate USDZ archive constraints including stored, aligned members and a root USD layer.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Root scene and one local image resolve as two members and one material map.

### Reuse and related fixtures

- [USD text layer](../cad/usda.md): Share prim path resolution and the restricted USD composition policy.

## Package directory and members

Implement `cad::fmt_usdz::inspect` against the pinned snapshot. Read root order rather than sorting filenames. Apply the USD text or crate reader and resolve nested asset paths within the package.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `root_layer`, `asset_count`, `variants`, `textures` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/usdz/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick a prim and toggle its packaged texture preview.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `cad::fmt_usdz::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A compressed or misaligned entry is reported as outside the supported USDZ profile.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/cad/test_fmt_usdz.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
