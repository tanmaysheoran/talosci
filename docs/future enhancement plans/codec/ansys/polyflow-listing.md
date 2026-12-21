# Polyflow listing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-listing` · **Names to test:** `.lst`, `.log`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_listing.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a documented Polyflow banner and solver-specific block headings.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A listing with two failed attempts and a successful third keeps all three.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Time series and tables

Implement `ansys::fmt_polyflow_listing::inspect` against the pinned snapshot. Scan increment summaries, iteration progress, warnings and termination lines with offsets. Retain repeated attempts independently.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `release`, `increments`, `iterations`, `warnings`, `termination` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-listing/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose an increment to inspect convergence and associated warnings.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_polyflow_listing::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unrelated build log never receives solver status.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_listing.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
