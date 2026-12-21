# Gerber artwork layers

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/gerber` · **Names to test:** `.gbr`, `.ger`, `.gtl`, `.gbl`, `.gts`, `.gbs`, `.gto`, `.gbo`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_gerber.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check extended Gerber format and aperture declarations. Treat filename layer conventions as hints subordinate to X2 file attributes.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A declared 1 mm circular flash measures 1 mm under both valid coordinate precisions.

## Vector sheets and layers

Implement `adjacent::fmt_gerber::inspect` against the pinned snapshot. Parse FS, MO, AD, aperture selection, draw/flash operations, polarity and regions. Handle only bounded, supported aperture macros; keep integer coordinates until scaling.

Keep native integer or decimal precision until mapping to display coordinates. Separate page, local and world transforms. Attach source IDs to marks and respect clipping, visibility and layer order.

Return `units`, `format`, `layer_function`, `apertures`, `flashes`, `regions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/gerber/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Overlay validated layers, switch polarity display and inspect flashed apertures.

Provide fit, zoom, pan and keyboard-accessible selection. Make uncertain scales explicit and disable physical measurements for uncalibrated images.

Implement `adjacent::fmt_gerber::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain original tables, handles, drawing instructions and paper-space settings. Display vectors and raster tiles are disposable. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing aperture definition leaves the affected feature unresolved.
- **Boundary case:** Test a nonzero origin and a rotated feature. The selected source ID must survive zoom and coordinate conversion without mirroring twice.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_gerber.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
