# SPECCTRA design interchange

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/specctra` · **Names to test:** `.dsn`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_specctra.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a pcb S-expression root and structure, placement or network sections.
2. **Disambiguate.** Include competing fixtures from [OrCAD Capture design](../adjacent/orcad.md). Keep ties ambiguous.
3. **Write the positive test first.** Two pins on one routed net highlight one connecting path.

### Reuse and related fixtures

- [Cadence Allegro board](../adjacent/cadence-board.md): Use explicit design and component mappings for linked board features.

## Vector sheets and layers

Implement `adjacent::fmt_specctra::inspect` against the pinned snapshot. Read resolution, units, board boundaries, library objects, placement and wiring. Qualify pin IDs by placed component.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `resolution`, `layers`, `placements`, `nets`, `routes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/specctra/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a network and highlight its route and endpoints.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_specctra::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A binary OrCAD design does not enter the parser.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_specctra.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
