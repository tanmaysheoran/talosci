# Airfoil coordinates

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/airfoil` · **Names to test:** `.dat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_airfoil.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check Selig or Lednicer ordering and plausible two-column profile geometry. Require context for anonymous numeric pairs.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md). Keep ties ambiguous.
3. **Write the positive test first.** A symmetric foil with points at ±0.05 at midchord has thickness 0.10 there.

## Time series and tables

Implement `systems::fmt_airfoil::inspect` against the pinned snapshot. Separate title, optional point counts and upper/lower surfaces. Retain duplicate leading or trailing edge points and native chord scale. Detect normalized coordinates only with evidence.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `profile_name`, `ordering`, `point_count`, `chord_range`, `surfaces` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/airfoil/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Zoom the leading edge and pick an original coordinate on either surface.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `systems::fmt_airfoil::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A solver report or polar table never becomes an airfoil.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/systems/test_fmt_airfoil.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
