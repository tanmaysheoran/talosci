# Ansys LS-DYNA time history binary database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/lsdyna-d3thdt` · **Names to test:** `d3thdt`, `d3thdt[0-9]*`, `.d3thdt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_lsdyna_d3thdt.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Apply d3plot control-block probing; require the d3thdt FILETYPE value pinned from a fixture before claiming. Treat the dotted suffix as a naming hint for renamed copies; validate the internal role independently.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer run with one history node: assert history_node_count=1 and state_count matches the output count.

### Reuse and related fixtures

- [Ansys LS-DYNA keyword input deck](../ansys/lsdyna-keyword-deck.md): Preserve job, part and node identifiers for links to a verified source deck.

## Time series and tables

Implement `ansys::fmt_lsdyna_d3thdt::inspect` against the pinned snapshot. Decode control and geometry for history subsets (`*DATABASE_HISTORY` nodes and elements); read state time, globals and subset variables into series across family files. Optional oracle: lasso-python. Variable labels follow control flags, not names.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `title`, `word_size`, `history_node_count`, `history_element_count`, `state_count`, `time_values`, `variable_names` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/lsdyna-d3thdt/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot selected node displacements and global energies versus time.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_lsdyna_d3thdt::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** d3plot renamed d3thdt: FILETYPE mismatch reroutes it to lsdyna-d3plot.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_lsdyna_d3thdt.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
