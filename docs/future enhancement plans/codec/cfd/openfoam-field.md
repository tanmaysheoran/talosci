# OpenFOAM volume and surface fields

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/openfoam-field` · **Names to test:** `U`, `p`, `T`, `k`, `omega`, `nut`, `phi`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_openfoam_field.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a time directory, FoamFile class and consistent object name; support other field names by class.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Uniform U=(3 4 0) gives magnitude 5 on every covered cell.

### Reuse and related fixtures

- [OpenFOAM case and marker](../cfd/openfoam-case.md): Use the same case root and regional time lookup. Permit a standalone file to return partial metadata.

## Indexed result reader

Implement `cfd::fmt_openfoam_field::inspect` against the pinned snapshot. Parse dimensions, uniform or nonuniform internalField and patch dictionaries. Bind volume values to cells and surface values to faces, respecting the mesh for that time.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `field_class`, `dimensions`, `association`, `components`, `patches` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/openfoam-field/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Change field, time and component; inspect patch values and source dimensions.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `cfd::fmt_openfoam_field::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A nonuniform list shorter than the mesh does not produce a contour.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_openfoam_field.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
