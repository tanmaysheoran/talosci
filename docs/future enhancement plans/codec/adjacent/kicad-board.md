# KiCad printed circuit board

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/kicad-board` · **Names to test:** `.kicad_pcb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_kicad_board.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require kicad_pcb S-expression root and known version.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-layer board with one via preserves connectivity on both layers.

## Vector sheets and layers

Implement `adjacent::fmt_kicad_board::inspect` against the pinned snapshot. Read layer stack, net IDs, footprint transforms, pads, tracks, vias and Edge.Cuts geometry. Apply front/back rotations and pad offsets in board coordinates.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `version`, `layers`, `footprints`, `nets`, `pads`, `board_bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/kicad-board/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle copper layers and highlight a selected net across pads and vias.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_kicad_board::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unknown layer IDs are flagged without assigning a default layer.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_kicad_board.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
