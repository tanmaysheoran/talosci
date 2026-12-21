# Rhinoceros 3DM

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/rhino` · **Names to test:** `.3dm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_rhino.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate the 3D Geometry File Format identification and archive version.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two block instances remain independently selectable.

## Scene graph and geometry

Implement `native::fmt_rhino::inspect` against the pinned snapshot. Use openNURBS or rhino3dm for settings, layers, mesh objects, block definitions and instances. Use render meshes where present and gate unsupported surface tessellation.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `archive_version`, `units`, `layers`, `objects`, `blocks` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/rhino/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle layers and select an instance to inspect its definition.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `native::fmt_rhino::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A NURBS surface without render mesh retains type and bounds only if known.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/native/test_fmt_rhino.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
