# Ansys LS-DYNA binout LSDA database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/lsdyna-binout` · **Names to test:** `binout`, `binout[0-9]*`, `.binout`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_lsdyna_binout.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Read the LSDA file header bytes (header length, integer, offset, command and type sizes, endianness; verify the byte map against the LSDA reference) and require a symbol table. Treat the dotted suffix as a naming hint for renamed copies; validate the internal role independently.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer run with `*DATABASE_GLSTAT`: assert directories includes glstat and the kinetic energy series length equals state_count.

### Reuse and related fixtures

- [Ansys LS-DYNA keyword input deck](../ansys/lsdyna-keyword-deck.md): Preserve job, part and node identifiers for links to a verified source deck.

## Time series and tables

Implement `ansys::fmt_lsdyna_binout::inspect` against the pinned snapshot. Walk LSDA command records into a directory tree (/glstat, /matsum, /nodout, /rcforc); read time and variable arrays lazily within caps; merge MPP family files. Optional oracle: lasso-python Binout; optional disabled-by-default DPF reader. Unknown type codes are skipped.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `directories`, `variable_names`, `state_count`, `time_range`, `family_member_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/lsdyna-binout/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a directory tree; selecting a variable plots it versus time.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_lsdyna_binout::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Symbol table offset beyond end of file: reject with out_of_bounds_pointer.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_lsdyna_binout.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
