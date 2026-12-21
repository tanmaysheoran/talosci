# Nastran bulk data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/nastran-bulk` · **Names to test:** `.bdf`, `.nas`, `.dat`, `.fem`, `.blk`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_nastran_bulk.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Recognize coherent executive, case-control or bulk card sequences. Detect shared OptiStruct cards without forcing the producer.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md), [Simcenter finite element model](../native/nx-fem.md), [Ansys ICEM CFD hexa blocking file](../ansys/icem-blocking.md). Keep ties ambiguous.
3. **Write the positive test first.** A CTRIA3 referencing three transformed grids has one face and the expected translated centroid.

## Static record parser

Implement `fea::fmt_nastran_bulk::inspect` against the pinned snapshot. Handle small, large and free fields, continuation IDs and implicit exponents. Index GRID, CORD2R, element, property, material and INCLUDE references; resolve coordinate frames before topology.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `solution`, `subcases`, `grids`, `elements`, `properties`, `coordinates` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/nastran-bulk/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by property and inspect GRID coordinates in local and basic systems.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_nastran_bulk::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Cyclic coordinate references stop only the affected elements.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_nastran_bulk.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
