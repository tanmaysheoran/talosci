# XFOIL aerodynamic polar

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/xfoil-polar` · **Names to test:** `.polar`, `.dat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_xfoil_polar.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require alpha, CL and CD column headers with compatible polar metadata.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md). Keep ties ambiguous.
3. **Write the positive test first.** Two Reynolds blocks at alpha 2 stay separate curves.

### Reuse and related fixtures

- [Airfoil coordinates](../systems/airfoil.md): Use an explicit profile link and retain the coordinate ordering when available.

## Time series and tables

Implement `systems::fmt_xfoil_polar::inspect` against the pinned snapshot. Parse Reynolds number, Mach and transition conditions per block. Preserve missing convergence rows, signed incidence, optional moment and transition columns.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `airfoil`, `reynolds`, `mach`, `ncrit`, `columns`, `samples` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/xfoil-polar/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch between drag polar and lift curve and inspect source rows.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `systems::fmt_xfoil_polar::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A failed numeric row creates a gap, never zero drag.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/systems/test_fmt_xfoil_polar.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
