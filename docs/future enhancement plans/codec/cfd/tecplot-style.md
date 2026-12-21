# Tecplot stylesheet

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/tecplot-style` · **Names to test:** `.sty`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_tecplot_style.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Tecplot style provenance and supported style statements.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Five ordered contour levels produce five labels.

### Reuse and related fixtures

- [Tecplot ASCII](../cfd/tecplot-ascii.md): Map compatible zone, variable and style keys to a common catalog.

## Static document records

Implement `cfd::fmt_tecplot_style::inspect` against the pinned snapshot. Extract contour levels, color definitions and axes from literal settings. Ignore macros and file operations.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `color_maps`, `levels`, `axes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/tecplot-style/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch contour styles and inspect their numeric levels.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `cfd::fmt_tecplot_style::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A LaTeX style package remains generic.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_tecplot_style.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
