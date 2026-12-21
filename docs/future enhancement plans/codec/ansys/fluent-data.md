# Ansys Fluent legacy data file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-data` · **Names to test:** `.dat`, `.dat.gz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_data.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Verify gzip framing first and inflate only during bounded inspection. Require a (0 or (1 header plus field sections 300, 2300 or 3300; reject ds.dat (/wb markers), Nastran BEGIN BULK and Polyflow data first.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Mechanical-generated MAPDL solver input (ds.dat)](../ansys/mechanical-solver-input.md), [Ansys Polyflow data file](../ansys/polyflow-data.md), [Abaqus printed output](../fea/abaqus-dat.md), [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md), [CalculiX printed output](../fea/calculix-print.md), [PERMAS input](../fea/permas-deck.md), [Tecplot ASCII](../cfd/tecplot-ascii.md), [Airfoil coordinates](../systems/airfoil.md), [XFOIL aerodynamic polar](../systems/xfoil-polar.md). Keep ties ambiguous.
3. **Write the positive test first.** Hand-authored data for the 1-cell case with SV_P value 101325: assert field_names includes pressure and the value equals 101325.

### Reuse and related fixtures

- [Ansys Fluent legacy case file (text or binary sections)](../ansys/fluent-case.md): Link case roles only after verifying the source context and zone identifiers.

## Indexed result reader

Implement `ansys::fmt_fluent_data::inspect` against the pinned snapshot. Read grid-size and field-section headers (field id, zone id, size, time levels, phases, first and last index); map ids via the documented SV table, keeping unknown ids numeric; read iteration and flow time. Pair with a case by explicit case association, zone ranges, matching topology and field cardinality. Reader dependency: gzip. Needs the case for geometry.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `fluent_release`, `iteration`, `flow_time`, `precision`, `phase_count`, `field_ids`, `field_names`, `paired_case` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-data/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Map cell values to a contour on paired case surfaces with a field picker; show the field list only when unpaired.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_fluent_data::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Data whose cell count differs from the paired case: metadata kept, contour refused, mismatched_case warning.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_data.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
