# CalculiX convergence history

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/calculix-convergence` · **Names to test:** `.cvg`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_calculix_convergence.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check convergence column headings and CalculiX job context.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two attempts at the same increment give two lines.

### Reuse and related fixtures

- [CalculiX input](../fea/calculix-deck.md): Use source set names and output requests to reconcile proven job records.

## Time series and tables

Implement `fea::fmt_calculix_convergence::inspect` against the pinned snapshot. Read increment, attempt, iteration and residual measures, retaining failed attempts and units.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `increments`, `attempts`, `residuals` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/calculix-convergence/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select an attempt and plot its residual decline.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `fea::fmt_calculix_convergence::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing residual creates a gap.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/fea/test_fmt_calculix_convergence.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
