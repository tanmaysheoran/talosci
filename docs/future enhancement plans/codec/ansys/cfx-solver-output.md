# Ansys CFX-Solver output log

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-solver-output` · **Names to test:** `.out`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_solver_output.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require ANSYS CFX Solver banner text, a CFX Command Language for Run section or OUTER LOOP ITERATION lines; reject generic .out logs.
2. **Disambiguate.** Include competing fixtures from [OptiStruct solver report](../fea/optistruct-log.md), [Patran neutral packets](../fea/patran-neutral.md), [Adams solver output](../fea/adams-log.md). Keep ties ambiguous.
3. **Write the positive test first.** Hand-authored log with two iterations and U-Mom, P-Mass rows: assert iteration_count=2 and equation_names=[U-Mom,P-Mass].

### Reuse and related fixtures

- [Ansys CFX results file](../ansys/cfx-results.md): Share run identity, time and monitor naming rules.

## Time series and tables

Implement `ansys::fmt_cfx_solver_output::inspect` against the pinned snapshot. Scan lines; capture release, job information, echoed CCL block, mesh statistics (Total Number of Nodes), vertical-bar residual rows (equation, rate, RMS, max) per iteration and the final termination message. Cap size; never re-run.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `cfx_release`, `iteration_count`, `equation_names`, `final_rms_residuals`, `node_count`, `run_completed`, `warning_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-solver-output/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot RMS residuals per equation; show the CCL echo collapsible.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_cfx_solver_output::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Log truncated before the termination message: run_completed=false, series kept.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_solver_output.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
