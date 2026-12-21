# OptiStruct input deck

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/optistruct` · **Names to test:** `.fem`, `.dat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_optistruct.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require OptiStruct-specific controls, optimization cards or provenance in addition to shared Nastran grammar.
2. **Disambiguate.** Include competing fixtures from [Simcenter finite element model](../native/nx-fem.md), [Nastran bulk data](../fea/nastran-bulk.md), [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Fluent legacy data file](../ansys/fluent-data.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md). Keep ties ambiguous.
3. **Write the positive test first.** A bounded thickness design variable preserves both limits.

### Reuse and related fixtures

- [Nastran bulk data](../fea/nastran-bulk.md): Where present, cross-check the bulk model's grid map, property IDs and local axes.

## Static record parser

Implement `fea::fmt_optistruct::inspect` against the pinned snapshot. Reuse bulk parsing. Index DESVAR, DRESP, DCONSTR and objective references, collecting bounds and links to design properties.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `design_variables`, `responses`, `constraints`, `objectives` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/optistruct/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Navigate a design variable to its associated response and elements.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_optistruct::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A pure Nastran deck remains shared.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_optistruct.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
