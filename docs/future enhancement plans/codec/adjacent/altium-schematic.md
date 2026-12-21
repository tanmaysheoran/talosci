# Altium schematic document

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/altium-schematic` · **Names to test:** `.SchDoc`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_altium_schematic.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require schematic-specific record types or approved document confirmation.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two units of one reference designator keep distinct pin groups.

### Reuse and related fixtures

- [Altium PCB document](../adjacent/altium-board.md): Keep document roles distinct when using the same licensed translator.

## Vector sheets and layers

Implement `adjacent::fmt_altium_schematic::inspect` against the pinned snapshot. Map owner indices, components, pins, wires, ports, sheet symbols and junctions using a supported importer. Preserve hierarchy and multipart component IDs.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `sheets`, `components`, `ports`, `pins`, `nets` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/altium-schematic/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a multipart symbol and inspect its connected pins.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_altium_schematic::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing owner record leaves affected pins unresolved.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_altium_schematic.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
