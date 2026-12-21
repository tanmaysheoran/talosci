# Mechanical APDL input command file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-input-deck` · **Names to test:** `.inp`, `.dat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_input_deck.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Reject Abaqus (`*HEADING`, `*ELEMENT` with TYPE=) and LS-DYNA keyword lines first; accept when most non-comment lines tokenize as APDL commands (/PREP7, ET, N, E, NBLOCK, SOLVE, FINISH) with ! comments. A generic .dat with clear MAPDL commands can be a manual deck. Delegate Workbench-marked ds.dat to the specialized reader.
2. **Disambiguate.** Include competing fixtures from [Abaqus input deck](../fea/abaqus-input.md), [CalculiX input](../fea/calculix-deck.md), [AVS unstructured cell data](../cfd/avs-ucd.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md). Keep ties ambiguous.
3. **Write the positive test first.** Hand-written deck with ET,1,185, eight N, one E, /SOLU, ANTYPE,0 and SOLVE: assert node_count=8 and analysis_type_hint=static.

### Reuse and related fixtures

- [Mechanical APDL CDWRITE coded database archive](../ansys/mapdl-cdb-archive.md): Reuse verified NBLOCK/EBLOCK interpretation for any confirmed coded database or embedded blocks.

## Static record parser

Implement `ansys::fmt_mapdl_input_deck::inspect` against the pinned snapshot. Tokenize statically, honoring $ separators and four-letter abbreviations; histogram commands; extract NBLOCK/EBLOCK blocks and literal N and E records; list /INPUT, `*USE`, CDREAD and /CWD targets as unresolved references. Flag parameter math, `*DO` and `*IF` as unevaluated. Never run MAPDL.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `command_histogram`, `analysis_type_hint`, `node_count`, `element_count`, `element_types`, `referenced_files`, `uses_parameters`, `uses_control_flow` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-input-deck/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a highlighted deck outlined by processor (/PREP7, /SOLU, /POST1); open a mesh panel when literal nodes exist.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_mapdl_input_deck::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Abaqus deck with `*ELEMENT`, TYPE=C3D8: not claimed; routed to Abaqus or generic text handling.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_input_deck.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
