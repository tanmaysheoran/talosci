# KiCad schematic

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/kicad-schematic` · **Names to test:** `.kicad_sch`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_kicad_schematic.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require kicad_sch root with version and symbol definitions.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two crossing wires without a junction remain two nets.

### Reuse and related fixtures

- [KiCad printed circuit board](../adjacent/kicad-board.md): Share project and entity names only with a confirmed board association.

## Vector sheets and layers

Implement `adjacent::fmt_kicad_schematic::inspect` against the pinned snapshot. Resolve hierarchical sheets, UUIDs, symbol instances, pin transforms, wires, labels and junctions. Keep crossings without junctions disconnected.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `sheets`, `symbols`, `wires`, `junctions`, `labels` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/kicad-schematic/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Navigate sheet instances and trace a selected connection.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_kicad_schematic::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing subsheet retains its parent sheet pin list.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_kicad_schematic.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
