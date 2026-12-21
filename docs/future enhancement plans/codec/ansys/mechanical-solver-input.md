# Mechanical-generated MAPDL solver input (ds.dat)

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mechanical-solver-input` · **Names to test:** `.dat`, `ds.dat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mechanical_solver_input.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a documented Workbench producer comment and section markers such as `/wb,file,start` corroborated by the pinned writer release. Exclude Fluent numeric sections, Nastran BEGIN BULK and Polyflow data.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md). Keep ties ambiguous.
3. **Write the positive test first.** ds.dat from the maintainer Static Structural block: assert wb_sections includes elem and load and node_count equals Mechanical mesh statistics.

### Reuse and related fixtures

- [Mechanical APDL input command file](../ansys/mapdl-input-deck.md): Share inert APDL command and literal reference handling.
- [Mechanical APDL CDWRITE coded database archive](../ansys/mapdl-cdb-archive.md): Reuse verified NBLOCK/EBLOCK interpretation for any confirmed coded database or embedded blocks.

## Static record parser

Implement `ansys::fmt_mechanical_solver_input::inspect` against the pinned snapshot. Split on /wb,SECTION,start and end markers (elem, contact, mat, load); parse nblock and eblock exactly like mapdl-cdb-archive; record et element types, mp materials, TARGE/CONTA contact pairs, load steps and ANTYPE. Treat parameter math and `*DO` loops as text. Never execute.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `workbench_release`, `analysis_type`, `node_count`, `element_count`, `element_types`, `contact_pair_count`, `load_step_count`, `material_count`, `wb_sections` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mechanical-solver-input/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render the mesh colored by element type with contact surfaces highlighted; side list maps wb sections and load steps to line ranges.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_mechanical_solver_input::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Fluent legacy data renamed ds.dat: missing /wb markers and present (300 sections route it to fluent-data.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mechanical_solver_input.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
