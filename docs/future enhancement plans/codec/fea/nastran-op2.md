# Nastran OUTPUT2

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/nastran-op2` · **Names to test:** `.op2`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_nastran_op2.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate Fortran record markers, byte order and OP2 table names. Detect exporter dialect separately.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A complex displacement 3+4i yields magnitude 5 for the chosen component.

### Reuse and related fixtures

- [Nastran bulk data](../fea/nastran-bulk.md): Where present, cross-check the bulk model's grid map, property IDs and local axes.

## Indexed result reader

Implement `fea::fmt_nastran_op2::inspect` against the pinned snapshot. Use an optional pyNastran OP2 reader for supported tables. Start with OUG displacements and OES stresses, preserving real/complex, subcase, layer and point IDs.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `tables`, `subcases`, `frequencies`, `fields`, `components` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/nastran-op2/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch result table, component and phase; link values to an ID-matched mesh.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_nastran_op2::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A mismatched trailing record size rejects the broken table.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_nastran_op2.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
