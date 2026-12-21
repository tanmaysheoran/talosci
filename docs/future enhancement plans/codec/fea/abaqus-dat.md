# Abaqus printed output

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/abaqus-dat` · **Names to test:** `.dat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_abaqus_dat.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Abaqus report headings and step or increment context.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md). Keep ties ambiguous.
3. **Write the positive test first.** A page break repeats headers without adding samples.

### Reuse and related fixtures

- [Abaqus input deck](../fea/abaqus-input.md): Share scoped entity labels and job references. Keyword commonality alone cannot identify a writer.

## Time series and tables

Implement `fea::fmt_abaqus_dat::inspect` against the pinned snapshot. Parse repeated page headers, table column names, Fortran exponents and overflow marks. Group by printed set, variable and step.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `steps`, `sets`, `tables`, `warnings` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/abaqus-dat/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a set and plot printed values over increments.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `fea::fmt_abaqus_dat::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Overflow asterisks produce a gap.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/fea/test_fmt_abaqus_dat.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
