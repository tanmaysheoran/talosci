# Ansys Fluent transcript

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-transcript` · **Names to test:** `.trn`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_transcript.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require text with Fluent banner lines and residual header rows (iter, continuity). Reject CFX transient results named NNN.trn inside run directories, which are binary.
2. **Disambiguate.** Include competing fixtures from [Ansys CFX transient solution](../ansys/cfx-transient.md). Keep ties ambiguous.
3. **Write the positive test first.** Hand-authored transcript with 3 residual rows over continuity and energy: assert iteration_count=3 and equation_names=[continuity,energy].

### Reuse and related fixtures

- [Ansys Fluent legacy case file (text or binary sections)](../ansys/fluent-case.md): Link case roles only after verifying the source context and zone identifiers.

## Time series and tables

Implement `ansys::fmt_fluent_transcript::inspect` against the pinned snapshot. Scan lines; capture release banner, read and write messages, warnings and residual table rows into per-equation series keyed by iteration; tolerate wrapped lines and repeated headers. Cap file size and series length.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `fluent_release`, `iteration_count`, `equation_names`, `final_residuals`, `warning_count`, `files_read` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-transcript/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot log-scale residuals per equation with an iteration cursor.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_fluent_transcript::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** CFX 100.trn binary in a case_001 directory: null bytes reject it here and cfx-results links it.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_transcript.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
