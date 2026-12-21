# CalculiX status

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/calculix-status` · **Names to test:** `.sta`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_calculix_status.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use CalculiX job context plus step and increment column layout.
2. **Disambiguate.** Include competing fixtures from [Abaqus status file](../fea/abaqus-sta.md). Keep ties ambiguous.
3. **Write the positive test first.** A cutback keeps both original and retried entries.

### Reuse and related fixtures

- [CalculiX input](../fea/calculix-deck.md): Use source set names and output requests to reconcile proven job records.

## Time series and tables

Implement `fea::fmt_calculix_status::inspect` against the pinned snapshot. Read STEP, INC, ATT, ITR and time columns, preserving unsuccessful attempt flags.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `steps`, `attempts`, `iterations`, `times` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/calculix-status/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by step and inspect increment size changes.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `fea::fmt_calculix_status::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An Abaqus status file is handled by the competing detector.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/fea/test_fmt_calculix_status.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
