# OptiStruct solver report

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/optistruct-log` · **Names to test:** `.out`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_optistruct_log.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require OptiStruct banner and iteration summaries.
2. **Disambiguate.** Include competing fixtures from [Ansys CFX-Solver output log](../ansys/cfx-solver-output.md), [Patran neutral packets](../fea/patran-neutral.md), [Adams solver output](../fea/adams-log.md). Keep ties ambiguous.
3. **Write the positive test first.** Three iterations yield three distinct objective records.

### Reuse and related fixtures

- [OptiStruct input deck](../fea/optistruct.md): For an OptiStruct run preserve design response IDs across the linked report and output.

## Time series and tables

Implement `fea::fmt_optistruct_log::inspect` against the pinned snapshot. Parse iteration, objective, feasibility and termination sections. Distinguish analysis residual from design iteration.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `iterations`, `objectives`, `violations`, `termination` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/optistruct-log/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot objective and inspect violations for one iteration.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `fea::fmt_optistruct_log::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unrelated CFX log remains unclaimed.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/fea/test_fmt_optistruct_log.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
