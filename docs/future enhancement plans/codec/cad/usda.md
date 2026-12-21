# USD text layer

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/usda` · **Names to test:** `.usda`, `.usd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_usda.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check a #usda version line even for generic .usd.
2. **Disambiguate.** Include competing fixtures from [USD crate](../cad/usdc.md). Keep ties ambiguous.
3. **Write the positive test first.** A two-variant wheel presents two choices and one selected branch.

## Scene graph and geometry

Implement `cad::fmt_usda::inspect` against the pinned snapshot. Use restricted OpenUSD Sdf layer inspection. Index prim specs, metersPerUnit, upAxis, sublayers and variant sets before composition. Permit only resolved snapshot dependencies.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `prims`, `variants`, `sublayers`, `axis`, `time_range` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/usda/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a prim path and switch among validated variants.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_usda::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A sublayer cycle is reported without repeated composition.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_usda.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
