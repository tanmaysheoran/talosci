# Dymola trajectory

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/dymola` · **Names to test:** `.mat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_dymola.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate Aclass and dataInfo mappings in a MAT result before overriding generic MAT inspection.
2. **Disambiguate.** Include competing fixtures from [Polyflow material file](../ansys/polyflow-material.md), [MATLAB MAT data](../systems/matlab-mat.md). Keep ties ambiguous.
3. **Write the positive test first.** A negated alias of value 3 displays -3 at the same sample.

### Reuse and related fixtures

- [MATLAB MAT data](../systems/matlab-mat.md): Share supported numeric array decoding with the relevant matrix conventions.

## Time series and tables

Implement `systems::fmt_dymola::inspect` against the pinned snapshot. Handle binTrans versus binNormal, referenced data matrices, alias signs and parameter versus time-varying values. Retain units from descriptions.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `variables`, `aliases`, `parameters`, `time_range`, `units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/dymola/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot selected variables on their actual time bases and inspect signed aliases.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `systems::fmt_dymola::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An invalid dataInfo column disables only its dependent curves.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/systems/test_fmt_dymola.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
