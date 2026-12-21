# Adams result channels

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/adams-results` · **Names to test:** `.res`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_adams_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Adams result channel structure and job identity before claiming .res.
2. **Disambiguate.** Include competing fixtures from [Ansys CFX results file](../ansys/cfx-results.md), [Ansys Polyflow results file](../ansys/polyflow-results.md), [Abaqus restart data](../fea/abaqus-restart.md). Keep ties ambiguous.
3. **Write the positive test first.** A three-sample channel preserves all time/value pairs.

### Reuse and related fixtures

- [Adams solver model](../fea/adams-model.md): Retain part and marker IDs and source coordinate frames for the corresponding model.

## Time series and tables

Implement `fea::fmt_adams_results::inspect` against the pinned snapshot. Index analysis, entity, component and time arrays through the documented result reader. Preserve translational and rotational units.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `analyses`, `channels`, `units`, `time_range` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/adams-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot a marker displacement and select an event time.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `fea::fmt_adams_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A CFX result is not an Adams time series.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/fea/test_fmt_adams_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
