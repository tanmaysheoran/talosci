# Text CNC and additive G-code

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/gcode` · **Names to test:** `.gcode`, `.gco`, `.nc`, `.ngc`, `.cnc`, `.tap`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_gcode.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a coherent machine dialect and sequence of commands. Exclude NetCDF binary .nc and generic numeric tables.
2. **Disambiguate.** Include competing fixtures from [NetCDF dataset](../cfd/netcdf.md). Keep ties ambiguous.
3. **Write the positive test first.** From origin, G21 G90 then G1 X10 then G91 and G1 X2 ends at X=12 mm.

## Layers and motion

Implement `manufacturing::fmt_gcode::inspect` against the pinned snapshot. Implement a bounded modal state machine for G20/21, G90/91, G0/1, supported G2/3 planes, feed and tool changes. Require explicit extrusion convention for print paths. Stop inferred motion after unsupported coordinate-changing instructions.

Keep a record-indexed state sequence. Distinguish declared process intent from explicitly defined positions and preserve continuity breaks, units and coordinate frames. Do not assume a starting pose.

Return `dialect`, `units`, `tools`, `move_counts`, `travel_bounds`, `unknown_codes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/gcode/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Scrub command order, filter tool changes and color rapid, feed and validated extrusion segments. Show source line per segment.

Provide a sequence cursor and synchronized source table. An unknown move or slice is a visible gap. Never expose a device-control action.

Implement `manufacturing::fmt_gcode::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve machine-specific metadata, exact numbers and instruction order. A simplified path cannot reconstruct the source. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unsupported macro invalidates subsequent position until a proven reset. Never issue device commands.
- **Boundary case:** Verify interrupted sequences do not join across missing data and switching display units leaves the original numeric records unchanged.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_gcode.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
