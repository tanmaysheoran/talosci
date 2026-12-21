# AutoCAD DXF

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/dxf` · **Names to test:** `.dxf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_dxf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check paired group codes and SECTION markers or the binary DXF sentinel.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One block inserted twice on different layers disappears one instance at a time.

## Vector sheets and layers

Implement `cad::fmt_dxf::inspect` against the pinned snapshot. Start with ASCII HEADER, TABLES, BLOCKS and ENTITIES. Read $INSUNITS, layers, extrusion axes, INSERT transforms, LINE, ARC and LWPOLYLINE bulges. Use optional ezdxf for binary and supported extensions.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `acad_version`, `units`, `layers`, `blocks`, `entity_counts` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/dxf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle layers and pick a block instance in model or paper space.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `cad::fmt_dxf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A self-inserting block stops at its cycle and preserves the other layer.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/cad/test_fmt_dxf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
