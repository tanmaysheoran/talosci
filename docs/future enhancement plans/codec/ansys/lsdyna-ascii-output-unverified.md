# Ansys LS-DYNA ASCII output candidate

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/lsdyna-ascii-output-unverified` · **Names to test:** `.asc`, `glstat`, `nodout`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_lsdyna_ascii_output_unverified.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Unverified role: LS-DYNA ASCII databases are normally extensionless (glstat, nodout). Accept .asc only with LS-DYNA banners and letter-spaced titles; reject PGP armor and ESRI ASCII grids (ncols, nrows). Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-authored glstat-style excerpt with two time blocks: assert state_count=2.

### Reuse and related fixtures

- [Ansys LS-DYNA keyword input deck](../ansys/lsdyna-keyword-deck.md): Preserve job, part and node identifiers for links to a verified source deck.

## Time series and tables

Implement `ansys::fmt_lsdyna_ascii_output_unverified::inspect` against the pinned snapshot. Prove naming by generating ASCII databases and l2a conversions in a licensed install. When accepted, parse time blocks and column headers into series per entity id. Column layouts differ per database kind.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `database_kind`, `lsdyna_release`, `entity_ids`, `variable_names`, `state_count`, `owner_verified` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/lsdyna-ascii-output-unverified/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Chart each variable per entity versus time.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_lsdyna_ascii_output_unverified::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** ESRI ASCII grid .asc: left unclaimed.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_lsdyna_ascii_output_unverified.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
