# Adams solver output

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/adams-log` · **Names to test:** `.out`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_adams_log.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check Adams solver headings and integration diagnostics.
2. **Disambiguate.** Include competing fixtures from [Ansys CFX-Solver output log](../ansys/cfx-solver-output.md), [OptiStruct solver report](../fea/optistruct-log.md), [Patran neutral packets](../fea/patran-neutral.md). Keep ties ambiguous.
3. **Write the positive test first.** Two warnings at one time remain two records.

### Reuse and related fixtures

- [Adams solver model](../fea/adams-model.md): Retain part and marker IDs and source coordinate frames for the corresponding model.

## Time series and tables

Implement `fea::fmt_adams_log::inspect` against the pinned snapshot. Parse simulation phase, integrator settings, event times and errors. Retain repeated timestamps.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `phases`, `integrator`, `events`, `errors` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/adams-log/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter events by phase and inspect reported convergence.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `fea::fmt_adams_log::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An interrupted solve is marked incomplete.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/fea/test_fmt_adams_log.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
