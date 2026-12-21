# Altium PCB document

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/altium-board` · **Names to test:** `.PcbDoc`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_altium_board.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use document-specific PCB records or a supported Altium importer; compound-file bytes alone are insufficient.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A rotated footprint preserves pad-center locations against the reference export.

## Vector sheets and layers

Implement `adjacent::fmt_altium_board::inspect` against the pinned snapshot. Read layer stack, board outline, nets, components and primitive positions through a release-aware adapter. Record conversion units and unsupported features.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `revision`, `layers`, `components`, `nets`, `primitives` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/altium-board/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter layers and inspect component pads in board coordinates.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_altium_board::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A SchDoc container renamed PcbDoc is rejected.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_altium_board.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
