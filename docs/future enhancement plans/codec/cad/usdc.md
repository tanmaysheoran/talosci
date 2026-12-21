# USD crate

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/usdc` · **Names to test:** `.usdc`, `.usd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_usdc.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate PXR-USDC crate identification and release with a pinned OpenUSD build.
2. **Disambiguate.** Include competing fixtures from [USD text layer](../cad/usda.md). Keep ties ambiguous.
3. **Write the positive test first.** A transform with samples at 0 and 24 exposes both authored times.

### Reuse and related fixtures

- [USD text layer](../cad/usda.md): Share prim path resolution and the restricted USD composition policy.

## Scene graph and geometry

Implement `cad::fmt_usdc::inspect` against the pinned snapshot. Read crate sections via the optional restricted layer reader. Load payloads on demand, bound time sample expansion and disable arbitrary plugin loading.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `crate_version`, `prims`, `payloads`, `time_samples` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/usdc/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Scrub a selected prim and display resolved versus deferred payloads.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_usdc::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An invalid section table reports invalid input without loading dependencies.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_usdc.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
