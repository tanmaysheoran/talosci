# Excellon drill data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/excellon` · **Names to test:** `.drl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_excellon.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check drill header, tool definitions and coordinate records. Distinguish Gerber drill exports.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two drills with one shared tool produce two hits and one tool.

### Reuse and related fixtures

- [Gerber artwork layers](../adjacent/gerber.md): Align coordinate origins and units before displaying an artwork overlay.

## Vector sheets and layers

Implement `adjacent::fmt_excellon::inspect` against the pinned snapshot. Read explicit units, zero suppression, coordinate precision and drill diameters. Track repeated hits and supported routed slots. Align with board artwork only through a known origin.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `units`, `precision`, `tools`, `hits`, `slots` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/excellon/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter drill hits by tool and inspect plated status only when supplied.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_excellon::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Ambiguous implicit decimal placement disables dimensional overlay.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_excellon.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
